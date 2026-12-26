use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{Database, DbError};
use crate::models::{
    AuthConfig, Collection, Environment, EnvironmentVariable, KeyValue, RequestSettings,
    ResponseExample, SavedRequest,
};

const FORMAT: &str = "900api-workspace-backup";
const VERSION: u32 = 1;
pub(crate) const MAX_BACKUP_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const SIZE_ERROR: &str = "Workspace backup exceeds the 64 MiB limit";
const MAX_RECORDS: usize = 100_000;
const MAX_FOLDER_DEPTH: usize = 128;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceBackup {
    format: String,
    version: u32,
    collections: Vec<Collection>,
    requests: Vec<SavedRequest>,
    examples: Vec<ResponseExample>,
    environments: Vec<Environment>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub(crate) struct BackupCounts {
    collections: usize,
    requests: usize,
    examples: usize,
    environments: usize,
}

fn invalid_backup(message: &str) -> DbError {
    DbError::Serialization(format!("Invalid workspace backup: {message}"))
}

fn unique_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Result<HashSet<&'a str>, DbError> {
    let mut unique = HashSet::new();
    for id in ids {
        if id.trim().is_empty() || !unique.insert(id) {
            return Err(invalid_backup("empty or duplicate record ID"));
        }
    }
    Ok(unique)
}

fn validate_object<T: DeserializeOwned>(raw: &str, field: &str) -> Result<(), DbError> {
    // Older clients treated empty fields as the corresponding empty object.
    if raw.is_empty()
        || (raw.trim_start().starts_with('{') && serde_json::from_str::<T>(raw).is_ok())
    {
        return Ok(());
    }
    Err(invalid_backup(field))
}

fn validate_rows<T: DeserializeOwned>(raw: &str, field: &str) -> Result<(), DbError> {
    if raw.is_empty() {
        return Ok(());
    }
    let Ok(Value::Array(rows)) = serde_json::from_str(raw) else {
        return Err(invalid_backup(field));
    };
    if rows
        .into_iter()
        .any(|row| !row.is_object() || serde_json::from_value::<T>(row).is_err())
    {
        return Err(invalid_backup(field));
    }
    Ok(())
}

impl WorkspaceBackup {
    pub(crate) fn counts(&self) -> BackupCounts {
        BackupCounts {
            collections: self.collections.len(),
            requests: self.requests.len(),
            examples: self.examples.len(),
            environments: self.environments.len(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), DbError> {
        self.validated_collection_order().map(|_| ())
    }

    fn validated_collection_order(&self) -> Result<Vec<&Collection>, DbError> {
        if self.format != FORMAT || self.version != VERSION {
            return Err(invalid_backup("unsupported format or version"));
        }

        let counts = self.counts();
        if counts.collections + counts.requests + counts.examples + counts.environments
            > MAX_RECORDS
        {
            return Err(invalid_backup("too many records"));
        }

        let ordered = self.collections_in_parent_order()?;
        let collection_ids: HashSet<_> = ordered.iter().map(|row| row.id.as_str()).collect();
        let request_ids = unique_ids(self.requests.iter().map(|row| row.id.as_str()))?;
        unique_ids(self.examples.iter().map(|row| row.id.as_str()))?;
        unique_ids(self.environments.iter().map(|row| row.id.as_str()))?;

        if self
            .requests
            .iter()
            .any(|row| !collection_ids.contains(row.collection_id.as_str()))
        {
            return Err(invalid_backup("request refers to a missing collection"));
        }

        if self
            .examples
            .iter()
            .any(|row| !request_ids.contains(row.request_id.as_str()))
        {
            return Err(invalid_backup("example refers to a missing request"));
        }

        if self
            .examples
            .iter()
            .any(|row| row.time_ms > i64::MAX as u64 || row.size_bytes as u64 > i64::MAX as u64)
        {
            return Err(invalid_backup(
                "response example exceeds the supported size or time range",
            ));
        }

        for request in &self.requests {
            validate_rows::<KeyValue>(&request.headers, "invalid request headers")?;
            validate_rows::<KeyValue>(&request.params, "invalid request parameters")?;
            validate_object::<AuthConfig>(&request.auth_config, "invalid request authentication")?;
            validate_object::<RequestSettings>(&request.settings, "invalid request settings")?;
        }
        for example in &self.examples {
            validate_object::<HashMap<String, String>>(
                &example.headers,
                "invalid response example headers",
            )?;
        }
        for environment in &self.environments {
            validate_rows::<EnvironmentVariable>(
                &environment.variables,
                "invalid environment variables",
            )?;
        }

        Ok(ordered)
    }

    fn collections_in_parent_order(&self) -> Result<Vec<&Collection>, DbError> {
        let collection_ids = unique_ids(self.collections.iter().map(|row| row.id.as_str()))?;
        let mut children = HashMap::<&str, Vec<&Collection>>::new();
        let mut pending = Vec::new();

        for row in &self.collections {
            match row.parent_id.as_deref() {
                Some(parent) if collection_ids.contains(parent) => {
                    children.entry(parent).or_default().push(row)
                }
                Some(_) => return Err(invalid_backup("collection refers to a missing parent")),
                None => pending.push((row, 1)),
            }
        }

        let mut ordered = Vec::with_capacity(self.collections.len());
        while let Some((row, depth)) = pending.pop() {
            if depth > MAX_FOLDER_DEPTH {
                return Err(invalid_backup("collection nesting is too deep"));
            }
            ordered.push(row);
            if let Some(rows) = children.remove(row.id.as_str()) {
                pending.extend(rows.into_iter().map(|child| (child, depth + 1)));
            }
        }
        if ordered.len() != self.collections.len() {
            return Err(invalid_backup("collection nesting contains a cycle"));
        }
        Ok(ordered)
    }
}

struct RestoreNames {
    used: HashSet<String>,
    next_suffix: HashMap<String, usize>,
}

impl RestoreNames {
    fn load(conn: &rusqlite::Connection, query: &str) -> Result<Self, DbError> {
        let mut statement = conn.prepare(query)?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(Self {
            used: rows.collect::<Result<_, _>>()?,
            next_suffix: HashMap::new(),
        })
    }

    fn claim(&mut self, name: &str) -> String {
        if self.used.insert(name.to_owned()) {
            return name.to_owned();
        }
        let suffix = self.next_suffix.entry(name.to_owned()).or_insert(1);
        loop {
            let candidate = if *suffix == 1 {
                format!("{name} (restored)")
            } else {
                format!("{name} (restored {suffix})")
            };
            *suffix += 1;
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
        }
    }
}

fn check_snapshot_budget(conn: &rusqlite::Connection) -> Result<(), DbError> {
    let count: usize = conn.query_row(
        "SELECT (SELECT count(*) FROM collections) + (SELECT count(*) FROM requests)
                + (SELECT count(*) FROM response_examples) + (SELECT count(*) FROM environments)",
        [],
        |row| row.get(0),
    )?;
    if count > MAX_RECORDS {
        return Err(invalid_backup("too many records"));
    }

    // Estimate the lower bound before materializing the snapshot. The file writer
    // enforces the exact limit including JSON escaping and structural overhead.
    let mut total_bytes = 0u64;
    for (table, columns) in [
        (
            "collections",
            &[
                "id",
                "name",
                "description",
                "parent_id",
                "created_at",
                "updated_at",
            ][..],
        ),
        (
            "requests",
            &[
                "id",
                "collection_id",
                "name",
                "method",
                "url",
                "headers",
                "params",
                "body_type",
                "body",
                "auth_type",
                "auth_config",
                "pre_request_script",
                "test_script",
                "settings",
                "created_at",
                "updated_at",
            ][..],
        ),
        (
            "response_examples",
            &[
                "id",
                "request_id",
                "name",
                "status_text",
                "headers",
                "body",
                "created_at",
            ][..],
        ),
        (
            "environments",
            &["id", "name", "variables", "created_at", "updated_at"][..],
        ),
    ] {
        let lengths = columns
            .iter()
            .map(|column| format!("COALESCE(length(CAST({column} AS BLOB)), 0)"))
            .collect::<Vec<_>>()
            .join(" + ");
        let query = format!("SELECT COALESCE(sum({lengths}), 0) FROM {table}");
        total_bytes += conn.query_row(&query, [], |row| row.get::<_, u64>(0))?;
        if total_bytes > MAX_BACKUP_BYTES {
            return Err(DbError::Serialization(SIZE_ERROR.to_owned()));
        }
    }
    Ok(())
}

impl Database {
    pub(crate) fn workspace_backup(&self) -> Result<WorkspaceBackup, DbError> {
        let transaction = self.conn.unchecked_transaction()?;
        check_snapshot_budget(&transaction)?;
        let collections = self.list_collections()?;
        let environments = self.list_environments()?;
        let mut requests = Vec::new();
        let mut examples = Vec::new();

        for collection in &collections {
            for request in self.list_requests(&collection.id)? {
                examples.extend(self.list_response_examples(&request.id)?);
                requests.push(request);
            }
        }

        transaction.commit()?;
        let backup = WorkspaceBackup {
            format: FORMAT.into(),
            version: VERSION,
            collections,
            requests,
            examples,
            environments,
        };
        backup.validate()?;
        Ok(backup)
    }

    pub(crate) fn restore_workspace_copies(
        &self,
        backup: &WorkspaceBackup,
    ) -> Result<BackupCounts, DbError> {
        let ordered = backup.validated_collection_order()?;
        let transaction = self.conn.unchecked_transaction()?;
        let mut root_names = RestoreNames::load(
            &transaction,
            "SELECT name FROM collections WHERE parent_id IS NULL",
        )?;
        let mut environment_names =
            RestoreNames::load(&transaction, "SELECT name FROM environments")?;
        let mut collection_ids = HashMap::<&str, String>::new();
        let mut request_ids = HashMap::<&str, String>::new();

        for row in ordered {
            let id = Uuid::new_v4().to_string();
            let parent = row
                .parent_id
                .as_deref()
                .map(|parent| &collection_ids[parent]);
            let name = match parent {
                Some(_) => row.name.clone(),
                None => root_names.claim(&row.name),
            };
            transaction.execute(
                "INSERT INTO collections (id, name, description, parent_id, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, name, row.description, parent, row.sort_order, row.created_at, row.updated_at],
            )?;
            collection_ids.insert(&row.id, id);
        }

        for row in &backup.requests {
            let id = Uuid::new_v4().to_string();
            transaction.execute(
                "INSERT INTO requests (id, collection_id, name, method, url, headers, params, body_type, body,
                 auth_type, auth_config, pre_request_script, test_script, settings, sort_order, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
                params![
                    id, collection_ids[row.collection_id.as_str()], row.name, row.method, row.url,
                    row.headers, row.params, row.body_type, row.body, row.auth_type, row.auth_config,
                    row.pre_request_script, row.test_script, row.settings, row.sort_order, row.created_at, row.updated_at
                ],
            )?;
            request_ids.insert(&row.id, id);
        }

        for row in &backup.examples {
            transaction.execute(
                "INSERT INTO response_examples (id, request_id, name, status, status_text, headers, body, time_ms, size_bytes, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    Uuid::new_v4().to_string(), request_ids[row.request_id.as_str()], row.name, row.status,
                    row.status_text, row.headers, row.body, row.time_ms, row.size_bytes, row.created_at
                ],
            )?;
        }

        for row in &backup.environments {
            transaction.execute(
                "INSERT INTO environments (id, name, variables, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![Uuid::new_v4().to_string(), environment_names.claim(&row.name), row.variables, row.created_at, row.updated_at],
            )?;
        }

        super::normalize_extreme_sort_orders(&transaction)?;
        transaction.commit()?;
        Ok(backup.counts())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn workspace_backup_validation_rejects_unlinked_and_cyclic_records() {
        let source = Database::open(Path::new(":memory:")).unwrap();
        let root = source.create_collection("Root", None).unwrap();
        let folder = source
            .create_collection_with_parent("Folder", None, Some(&root.id))
            .unwrap();
        let mut backup = source.workspace_backup().unwrap();
        assert_eq!(backup.collections[0].id, root.id);

        backup.collections[0].parent_id = Some(folder.id);
        assert!(backup.validate().unwrap_err().to_string().contains("cycle"));
        backup.collections[0].parent_id = Some("missing".into());
        assert!(backup
            .validate()
            .unwrap_err()
            .to_string()
            .contains("missing parent"));
        backup.collections[0].parent_id = None;

        backup.collections.push(root);
        assert!(backup
            .validate()
            .unwrap_err()
            .to_string()
            .contains("duplicate record ID"));
    }

    #[test]
    fn workspace_backup_restore_rolls_back_after_database_failure() {
        let source = Database::open(Path::new(":memory:")).unwrap();
        source.create_collection("Backup root", None).unwrap();
        source.create_environment("Backup environment").unwrap();
        let backup = source.workspace_backup().unwrap();

        let destination = Database::open(Path::new(":memory:")).unwrap();
        let existing = destination.create_collection("Existing", None).unwrap();
        destination
            .conn
            .execute_batch(
                "CREATE TRIGGER reject_environment BEFORE INSERT ON environments
             BEGIN SELECT RAISE(ABORT, 'fixture failure'); END;",
            )
            .unwrap();
        assert!(destination.restore_workspace_copies(&backup).is_err());
        let collections = destination.list_collections().unwrap();
        assert_eq!(collections.len(), 1);
        assert_eq!(collections[0].id, existing.id);
        assert!(destination.list_environments().unwrap().is_empty());
    }
}
