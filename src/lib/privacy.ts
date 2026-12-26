import { invoke } from './tauri'
import { writable } from 'svelte/store'
import { REST_DRAFT_STORAGE_KEY, isSensitiveCredentialKey, safeCredentialValue, sanitizeCredentialUrl } from './restDraftStorage'

export const PRIVATE_SESSION_KEY = '900api-shared-computer'
export const ENVIRONMENT_SELECTION_KEY = '900api-active-environment'
let forcedPrivate = false

export function isPrivateSession(): boolean {
  if (forcedPrivate) return true
  try { return localStorage.getItem(PRIVATE_SESSION_KEY) === 'on' } catch { return true }
}

export const privateSession = writable(isPrivateSession())
export const privacyResetGeneration = writable(0)

/** Stop recovery writes before any asynchronous reset begins. */
export async function resetPrivateSession(nextPrivate: boolean, clearHistory: boolean): Promise<void> {
  forcedPrivate = true
  privateSession.set(true)
  privacyResetGeneration.update((value) => value + 1)
  const failures: string[] = []

  // Removing the two recovery values first can free space for the safe preference.
  // Attempt each operation independently, including the native reset, so that one
  // unavailable storage operation cannot prevent the others from being cleared.
  try { localStorage.removeItem(REST_DRAFT_STORAGE_KEY) } catch { failures.push('Could not remove REST draft recovery data') }
  try { localStorage.removeItem(ENVIRONMENT_SELECTION_KEY) } catch { failures.push('Could not remove the selected environment') }

  let privatePreferenceSaved = false
  try {
    localStorage.setItem(PRIVATE_SESSION_KEY, 'on')
    privatePreferenceSaved = true
  } catch {
    // Retry after the native reset, even if it fails.
  }

  try {
    await invoke('reset_private_session', { clearHistory })
  } catch {
    failures.push(clearHistory ? 'Could not complete the native session reset; request history may not have been cleared' : 'Could not complete the native session reset')
  }

  if (!privatePreferenceSaved) {
    try {
      localStorage.setItem(PRIVATE_SESSION_KEY, 'on')
    } catch {
      failures.push('Could not save the shared-computer preference')
    }
  }

  if (failures.length) throw new Error(failures.join('. '))
  if (!nextPrivate) {
    try { localStorage.setItem(PRIVATE_SESSION_KEY, 'off') } catch {
      throw new Error('Could not save the regular-mode preference')
    }
  }
}

// Redact request credentials from the persisted copy, leaving the live suite untouched.
export function sanitizeSuiteSnapshot(snapshot: string): string {
  const suites: unknown = JSON.parse(snapshot)
  if (!Array.isArray(suites)) throw new Error('Invalid test suites')
  const authSettings = new Set(['auth_type', 'api_key_name', 'api_key_in', 'oauth2_token_type', 'aws_region', 'aws_service', 'hawk_algorithm'])
  const safeRows = (rows: unknown, keyName: string) => Array.isArray(rows) ? rows.map((row: unknown) => {
    if (!row || typeof row !== 'object') return row
    const item = row as Record<string, unknown>
    return typeof item.key === 'string' && typeof item.value === 'string' && isSensitiveCredentialKey(item.key, keyName)
      ? { ...item, value: safeCredentialValue(item.value) } : item
  }) : rows
  return JSON.stringify(suites.map((suite: unknown) => {
    if (!suite || typeof suite !== 'object') return suite
    const item = suite as Record<string, unknown>
    if (!item.request || typeof item.request !== 'object') return item
    const request = item.request as Record<string, unknown>
    const auth = request.auth && typeof request.auth === 'object' && !Array.isArray(request.auth)
      ? Object.fromEntries(Object.entries(request.auth).map(([key, value]) => [key,
          authSettings.has(key) || typeof value !== 'string' ? value : safeCredentialValue(value)]))
      : request.auth
    const keyName = auth && typeof auth === 'object' && 'api_key_name' in auth && typeof auth.api_key_name === 'string' ? auth.api_key_name : ''
    return { ...item, request: { ...request,
      url: typeof request.url === 'string' ? sanitizeCredentialUrl(request.url, keyName) : request.url,
      headers: safeRows(request.headers, keyName), params: safeRows(request.params, keyName), auth,
    } }
  }))
}
