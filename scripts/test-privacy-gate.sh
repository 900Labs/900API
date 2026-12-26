#!/usr/bin/env bash
set -euo pipefail

repo_root=$(git rev-parse --show-toplevel)
cd "$repo_root"

test_dir=".privacy-gate-check-$$"
cleanup() {
  rm -rf "$test_dir"
}
trap cleanup EXIT

./scripts/verify-public-release.sh >/dev/null

mkdir "$test_dir"
credential_name='api_''key'
credential_value='release-fixture-value-1234'
test_files=(
  '.env'
  'fixture.pem'
  'fixture.key'
  'fixture.txt'
  'fixture'
  '.github/fixture.yml'
)

for test_file in "${test_files[@]}"; do
  mkdir -p "$(dirname "$test_dir/$test_file")"
  printf '%s="%s"\n' "$credential_name" "$credential_value" > "$test_dir/$test_file"
  if output=$(./scripts/verify-public-release.sh 2>&1); then
    echo "FAIL: privacy gate missed $test_file"
    exit 1
  fi
  if [[ "$output" != *"possible hardcoded credential found"* ]]; then
    echo "FAIL: privacy gate failed for an unexpected reason while scanning $test_file"
    echo "$output"
    exit 1
  fi
  if [[ "$output" == *"$credential_value"* ]]; then
    echo "FAIL: privacy gate disclosed credential fixture"
    exit 1
  fi
  rm "$test_dir/$test_file"
done

# Construct credential assignments at runtime so the test itself contains no fixture secret.
assignment_file="$test_dir/assignments.json"
for key in 'pass'"word" 'sec'"ret" 'to'"ken" 'api_'"key"; do
  printf '{"%s":"%s"}\n' "$key" "$credential_value" > "$assignment_file"
  if output=$(/bin/bash scripts/verify-public-release.sh 2>&1); then
    echo "FAIL: privacy gate missed quoted credential key"; exit 1
  fi
  [[ "$output" == *"possible hardcoded credential found"* ]] || { echo "FAIL: unexpected credential result"; exit 1; }
  [[ "$output" != *"$credential_value"* ]] || { echo "FAIL: privacy gate disclosed credential fixture"; exit 1; }
done
printf '%s=%s\n' 'ACCESS_'"TOKEN" "$credential_value" > "$assignment_file"
if /bin/bash scripts/verify-public-release.sh >/dev/null 2>&1; then echo "FAIL: privacy gate missed unquoted assignment"; exit 1; fi
printf '{"%s":"%s"}\n' 'pass'"word" '{{example_variable}}' > "$assignment_file"
/bin/bash scripts/verify-public-release.sh >/dev/null
rm "$assignment_file"

# Bash 3 does not interpret \u escapes; test the portable UTF-8 bytes directly.
punctuation_file="$test_dir/punctuation.txt"
printf '%s\n' $'\342\200\224' > "$punctuation_file"
if output=$(/bin/bash scripts/verify-public-release.sh 2>&1); then echo "FAIL: privacy gate missed em dash"; exit 1; fi
[[ "$output" == *"em dash found"* ]] || { echo "FAIL: unexpected punctuation result"; exit 1; }
rm "$punctuation_file"

email_file="$test_dir/emails.txt"
allowed_email='security@900labs.com'
unexpected_email='private-fixture@'"outside"'.invalid'
printf '%s %s\n' "$allowed_email" "$unexpected_email" > "$email_file"
if output=$(./scripts/verify-public-release.sh 2>&1); then
  echo "FAIL: privacy gate missed unexpected email on an allowed-email line"
  exit 1
fi
[[ "$output" == *"unintended email address found"* ]] || { echo "FAIL: unexpected email scan result"; exit 1; }
[[ "$output" != *"$unexpected_email"* ]] || { echo "FAIL: privacy gate disclosed email fixture"; exit 1; }
rm "$email_file"

binary_file="$test_dir/fixture.bin"
printf '\0%s="%s"\n' "$credential_name" "$credential_value" > "$binary_file"
./scripts/verify-public-release.sh >/dev/null
rm "$binary_file"

# A broken scanner must never be reported as a clean scan.
mkdir "$test_dir/bin"
printf '#!/usr/bin/env bash\necho scanner-private-fixture >&2\nexit 2\n' > "$test_dir/bin/rg"
chmod +x "$test_dir/bin/rg"
if output=$(PATH="$repo_root/$test_dir/bin:$PATH" ./scripts/verify-public-release.sh 2>&1); then
  echo "FAIL: privacy gate accepted scanner failure"
  exit 1
fi
[[ "$output" == *"scanner error"* ]] || { echo "FAIL: unexpected scanner failure"; exit 1; }
[[ "$output" != *"scanner-private-fixture"* ]] || { echo "FAIL: scanner stderr disclosed"; exit 1; }

rm "$test_dir/bin/rg"
printf '#!/usr/bin/env bash\nexit 2\n' > "$test_dir/bin/git"
chmod +x "$test_dir/bin/git"
if PATH="$repo_root/$test_dir/bin:$PATH" ./scripts/verify-public-release.sh >/dev/null 2>&1; then
  echo "FAIL: privacy gate accepted file enumeration failure"
  exit 1
fi

echo "900API privacy gate self-test passed"
