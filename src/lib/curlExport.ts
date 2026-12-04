type Row = { key: string; value: string }
export type CurlInput = {
  method: string; url: string; headers: Row[]; fields: Row[]; body: string; bodyType: string
  sendBody: boolean; hasParams: boolean; authType: string; basic: string | null
  timeout: number; connectTimeout: number; followRedirects: boolean; verifySsl: boolean; proxy: string
}

const quote = (value: string) => "'" + value.replace(/'/g, "'\\''") + "'"
const token = /^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/

export function buildCurl(input: CurlInput): string {
  if (!token.test(input.method)) throw new Error('Invalid HTTP method for cURL.')
  const values = [input.url, input.body, input.proxy, input.basic ?? '', ...input.fields.flatMap(f => [f.key, f.value])]
  if (values.some(value => value.includes('\0'))) throw new Error('cURL cannot represent NUL characters.')
  for (const header of input.headers) {
    if (!token.test(header.key) || /[\0\r\n]/.test(header.value)) throw new Error('Invalid HTTP header for cURL.')
  }
  const lines = [`curl --disable --globoff --proto '=http,https' --request ${quote(input.method)} --url ${quote(input.url)}`]
  lines.push(`  --max-time ${Math.ceil(input.timeout / 1000)}`)
  lines.push(`  --connect-timeout ${Math.ceil(input.connectTimeout / 1000)}`)
  let url: URL | null = null
  try { url = new URL(input.url) } catch { /* Template URLs remain usable without redirects. */ }
  const publicRequest = (input.method === 'GET' || input.method === 'HEAD') && input.authType === 'none'
    && input.headers.length === 0 && !input.hasParams && !input.sendBody && url !== null
    && !url.username && !url.password && !url.search
  if (input.followRedirects && publicRequest && url?.protocol === 'https:') {
    lines.push("  --proto-redir '=https' --location")
  }
  if (!input.verifySsl) lines.push('  --insecure')
  if (input.proxy.trim()) lines.push(`  --proxy ${quote(input.proxy.trim())}`)
  if (input.basic) lines.push(`  --user ${quote(input.basic)}`)
  for (const header of input.headers) lines.push(`  --header ${quote(`${header.key}: ${header.value}`)}`)
  if (input.sendBody) {
    if (input.bodyType === 'form_data' || input.bodyType === 'x_www_form_urlencoded') {
      for (const field of input.fields) {
        if (/[=;@\r\n]/.test(field.key)) throw new Error('Invalid form field name for cURL.')
        const option = input.bodyType === 'form_data' ? '--form-string' : '--data-urlencode'
        lines.push(`  ${option} ${quote(`${field.key}=${field.value}`)}`)
      }
    } else lines.push(`  --data-raw ${quote(input.body)}`)
  }
  return '# POSIX shell\n' + lines.join(' \\\n')
}
