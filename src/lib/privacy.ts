import { invoke } from './tauri'
import { REST_DRAFT_STORAGE_KEY } from './restDraftStorage'

export const PRIVATE_SESSION_KEY = '900api-shared-computer'
export const ENVIRONMENT_SELECTION_KEY = '900api-active-environment'
let forcedPrivate = false

export function isPrivateSession(): boolean {
  if (forcedPrivate) return true
  try { return localStorage.getItem(PRIVATE_SESSION_KEY) === 'on' } catch { return true }
}

/** Stop recovery writes before any asynchronous reset begins. */
export async function resetPrivateSession(nextPrivate: boolean, clearHistory: boolean): Promise<void> {
  forcedPrivate = true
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
    failures.push('Could not complete the native session reset')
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
