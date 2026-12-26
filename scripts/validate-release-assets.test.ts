import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { validateReleaseAssets } from './validate-release-assets.mjs'

const requiredArtifacts = [
  ['macOS arm64 DMG', '900API_0.2.1_aarch64.dmg'],
  ['macOS Intel DMG', '900API_0.2.1_x64.dmg'],
  ['Linux AppImage', '900API_0.2.1_amd64.AppImage'],
  ['Debian package', '900API_0.2.1_amd64.deb'],
  ['RPM package', '900API-0.2.1-1.x86_64.rpm'],
  ['Windows MSI', '900API_0.2.1_x64_en-US.msi'],
  ['Windows setup executable', '900API_0.2.1_x64-setup.exe'],
  ['Windows offline setup executable', '900API_0.2.1_x64-offline-setup.exe'],
] as const

const optionalArchives = [
  '900API_0.2.1_aarch64.app.tar.gz',
  '900API_0.2.1_x64.app.tar.gz',
] as const

describe('release artifact validation', () => {
  let directory = ''

  beforeEach(() => {
    directory = mkdtempSync(join(tmpdir(), '900api-release-assets-'))
  })

  afterEach(() => {
    rmSync(directory, { recursive: true, force: true })
  })

  function writeArtifacts(excludedName?: string) {
    for (const [, file] of requiredArtifacts) {
      if (file !== excludedName) writeFileSync(join(directory, file), 'release artifact')
    }
  }

  it('accepts the complete v0.2.1 set with optional app archives before checksums', () => {
    writeArtifacts()
    for (const file of optionalArchives) writeFileSync(join(directory, file), 'app archive')

    const result = validateReleaseAssets(directory, 'v0.2.1')

    expect(result.version).toBe('0.2.1')
    expect(result.validated).toHaveLength(8)
    expect(result.optionalArchives).toEqual(optionalArchives)
  })

  it('rejects a manifest during assembly', () => {
    writeArtifacts()
    writeFileSync(join(directory, 'SHA256SUMS.txt'), 'old checksums')
    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow('Unexpected release asset: SHA256SUMS.txt')
  })

  it('requires an exact, verified manifest in checksum mode', () => {
    writeArtifacts()
    expect(() => validateReleaseAssets(directory, '0.2.1', { requireChecksums: true })).toThrow('Missing required checksum manifest')
    const hash = createHash('sha256').update('release artifact').digest('hex')
    const manifest = requiredArtifacts.map(([, file]) => `${hash}  ${file}\n`).join('')
    writeFileSync(join(directory, 'SHA256SUMS.txt'), manifest)
    expect(validateReleaseAssets(directory, '0.2.1', { requireChecksums: true }).validated).toHaveLength(8)
    writeFileSync(join(directory, 'SHA256SUMS.txt'), manifest + `${hash}  extra.txt\n`)
    expect(() => validateReleaseAssets(directory, '0.2.1', { requireChecksums: true })).toThrow('does not match')
    writeFileSync(join(directory, 'SHA256SUMS.txt'), manifest.replace(hash, '0'.repeat(64)))
    expect(() => validateReleaseAssets(directory, '0.2.1', { requireChecksums: true })).toThrow('Checksum mismatch')
  })

  it('rejects symlinks and directories instead of silently ignoring them', () => {
    writeArtifacts()
    symlinkSync(join(directory, requiredArtifacts[0][1]), join(directory, 'unexpected-link'))
    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow('Non-regular release asset')
    rmSync(join(directory, 'unexpected-link'))
    mkdirSync(join(directory, 'unexpected-directory'))
    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow('Non-regular release asset')
  })

  it.each(requiredArtifacts)('rejects a missing %s', (name, file) => {
    writeArtifacts(file)

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      `Missing required release artifact: ${name}`,
    )
  })

  it('rejects an OtherProduct file masquerading as a required suffix', () => {
    writeArtifacts()
    writeFileSync(join(directory, 'OtherProduct_0.2.1_aarch64.dmg'), 'other product')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Unexpected release asset: OtherProduct_0.2.1_aarch64.dmg',
    )
  })

  it('rejects a stale 900API package alongside the current package set', () => {
    writeArtifacts()
    writeFileSync(join(directory, '900API_0.2.0_aarch64.dmg'), 'stale package')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Unexpected release asset: 900API_0.2.0_aarch64.dmg',
    )
  })

  it('rejects a stale 900API app archive', () => {
    writeArtifacts()
    writeFileSync(join(directory, '900API_0.2.0_aarch64.app.tar.gz'), 'stale archive')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Unexpected release asset: 900API_0.2.0_aarch64.app.tar.gz',
    )
  })

  it('rejects duplicate required artifacts', () => {
    writeArtifacts()
    writeFileSync(join(directory, '900API-0.2.1-2.x86_64.rpm'), 'duplicate RPM')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Duplicate required release artifact: RPM package',
    )
  })

  it('rejects an unexpected regular release asset', () => {
    writeArtifacts()
    writeFileSync(join(directory, 'release-notes.txt'), 'unexpected file')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Unexpected release asset: release-notes.txt',
    )
  })

  it('rejects an empty expected platform artifact', () => {
    writeArtifacts('900API_0.2.1_x64_en-US.msi')
    writeFileSync(join(directory, '900API_0.2.1_x64_en-US.msi'), '')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Windows MSI artifact is empty',
    )
  })

  it('rejects an empty offline installer', () => {
    writeArtifacts('900API_0.2.1_x64-offline-setup.exe')
    writeFileSync(join(directory, '900API_0.2.1_x64-offline-setup.exe'), '')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Windows offline setup executable artifact is empty',
    )
  })

  it('rejects a stale offline installer alongside the current set', () => {
    writeArtifacts()
    writeFileSync(join(directory, '900API_0.2.0_x64-offline-setup.exe'), 'stale')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      'Unexpected release asset: 900API_0.2.0_x64-offline-setup.exe',
    )
  })

  it.each(optionalArchives)('rejects an empty optional app archive: %s', (file) => {
    writeArtifacts()
    writeFileSync(join(directory, file), '')

    expect(() => validateReleaseAssets(directory, '0.2.1')).toThrow(
      `Optional app archive is empty: ${file}`,
    )
  })
})
