/** Identifies results that still belong to the latest requested refresh. */
export function latestRefresh() {
  let generation = 0
  return {
    begin: () => ++generation,
    invalidate: () => { generation++ },
    isCurrent: (token: number) => token === generation,
  }
}
