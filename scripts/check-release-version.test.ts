import { describe, expect, it } from 'vitest'
import { version } from '../package.json'
import { validateReleaseVersions } from './check-release-version.mjs'

describe('release version validation', () => {
  it('accepts the tag matching every package version', () => {
    expect(validateReleaseVersions(`v${version}`)).toBe(version)
  })

  it('rejects a tag that does not match repository versions', () => {
    expect(() => validateReleaseVersions('v0.2.0')).toThrow('does not match release tag')
  })

  it('rejects malformed tags', () => {
    expect(() => validateReleaseVersions(`release-${version}`)).toThrow('form vX.Y.Z')
    expect(() => validateReleaseVersions('v01.2.0')).toThrow('not valid semantic versioning')
  })
})
