import { writable } from 'svelte/store'
import { latestRefresh } from './latest'

export type SavedRequestData = {
  id: string
  collectionId: string
  name: string
  method: string
  url: string
  headers: string
  params: string
  bodyType: string
  body: string
  authType: string
  authConfig: string
  settings: string
  preRequestScript: string
  testScript: string
}

// A later tab or collection selection supersedes pending palette lookups.
export const requestSelection = latestRefresh()
export const loadRequestStore = writable<SavedRequestData | null>(null)

export type CollectionData = {
  id: string
  name: string
  description: string | null
  parent_id: string | null
  sort_order: number
}

export type EnvironmentData = {
  id: string
  name: string
  variables: { key: string; value: string; enabled: boolean }[]
}

export const activeEnvironmentStore = writable<EnvironmentData | null>(null)
