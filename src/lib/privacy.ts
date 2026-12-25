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
  // Persist the safe state first; failures must never switch to regular mode.
  localStorage.setItem(PRIVATE_SESSION_KEY, 'on')
  await invoke('reset_private_session', { clearHistory })
  localStorage.removeItem(REST_DRAFT_STORAGE_KEY)
  localStorage.removeItem(ENVIRONMENT_SELECTION_KEY)
  if (!nextPrivate) localStorage.setItem(PRIVATE_SESSION_KEY, 'off')
}
