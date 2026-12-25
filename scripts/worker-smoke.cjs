const { spawnSync } = require('node:child_process');
const assert = require('node:assert/strict');
const executable = process.argv[2];
assert.ok(executable, 'expected extracted packaged application executable');
const status = Buffer.alloc(2); status.writeUInt16BE(200);
const field = value => { const data = Buffer.from(value); const size = Buffer.alloc(4); size.writeUInt32BE(data.length); return Buffer.concat([size, data]); };
for (const [label, expected] of [['pass', true], ['false', false]]) {
  const input = Buffer.concat([status, field(`test('${label}', ${expected});`), field('{}'), field('{}')]);
  const result = spawnSync(executable, ['--internal-script-worker'], { input, env: {}, timeout: 10000, encoding: 'utf8' });
  console.log(JSON.stringify({ executable, label, status: result.status, signal: result.signal, stdout: result.stdout, stderr: result.stderr, error: result.error?.message }));
  assert.ifError(result.error); assert.equal(result.status, 0); assert.equal(result.signal, null);
  const output = JSON.parse(result.stdout);
  assert.equal(output.error, null); assert.equal(output.test_results.length, 1);
  assert.equal(output.test_results[0].name, label); assert.equal(output.test_results[0].passed, expected);
}
