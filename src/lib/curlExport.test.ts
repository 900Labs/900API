import { describe, expect, it } from 'vitest'
import { buildCurl, type CurlInput } from './curlExport'

const base: CurlInput = {
  method: 'POST', url: 'https://example.com/{{name}}', headers: [{ key: 'X-Test', value: "a'b" }],
  fields: [], body: '@ordinary', bodyType: 'raw', sendBody: true, hasParams: false,
  authType: 'none', basic: null, timeout: 10000, connectTimeout: 1000,
  followRedirects: true, verifySsl: true, proxy: '',
}

describe('cURL export', () => {
  it('renders literal arguments and suppresses redirects for data', () => {
    const result = buildCurl(base)
    expect(result).toContain("# POSIX shell\ncurl --disable --globoff")
    expect(result).toContain("--url 'https://example.com/{{name}}'")
    expect(result).toContain("--header 'X-Test: a'\\''b'")
    expect(result).toContain("--data-raw '@ordinary'")
    expect(result).not.toContain('--location')
    expect(buildCurl({ ...base, bodyType: 'form_data', fields: [{ key: 'file', value: '@ordinary' }] })).toContain("--form-string 'file=@ordinary'")
  })
  it('rejects invalid headers and follows only safe HTTPS redirects', () => {
    expect(() => buildCurl({ ...base, headers: [{ key: '@file', value: 'x' }] })).toThrow()
    expect(() => buildCurl({ ...base, headers: [{ key: 'X-Test', value: 'x\ny' }] })).toThrow()
    const clean = { ...base, method: 'GET', url: 'https://example.com/', headers: [], sendBody: false }
    expect(buildCurl(clean)).toContain("--proto-redir '=https' --location")
    expect(buildCurl({ ...clean, url: 'http://example.com/' })).not.toContain('--location')
  })
})
