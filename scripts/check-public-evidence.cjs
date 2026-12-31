// Scan tracked content without echoing the offending content into CI logs.
const { execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');

function violations(file, content) {
  const found = [];
  if (/\.(?:log|raw)(?:\.|$)/i.test(file) || file.startsWith('.local-logs/')) {
    found.push('raw process capture');
  }
  const legacyIdentity = ['thien', 'gbp'].join('');
  if (content.toLowerCase().includes(legacyIdentity)) found.push('legacy identity');
  if (/(?:\/(?:Users|home)\/|[A-Za-z]:[\\/]Users[\\/])/i.test(content)) {
    found.push('personal home path');
  }
  if (/\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9]{20,})\b/.test(content)
      || /-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----/.test(content)) {
    found.push('credential-like content');
  }
  if (file.startsWith('docs/audits/')) {
    if (/(?:^|[\s`"'(])(?:\/[A-Za-z][^\s`"')]*\/|[A-Za-z]:[\\/])/m.test(content)) {
      found.push('absolute path in audit');
    }
    if (/\b(?:\d{1,3}\.){3}\d{1,3}\b/.test(content)) found.push('machine address in audit');
  }
  return found;
}

if (process.argv.includes('--self-test')) {
  const audit = 'docs/audits/example/PASS.md';
  assert.deepEqual(violations(audit, 'PASS: 184 unit tests; 18 integration tests.'), []);
  assert(violations('raw.log', '').includes('raw process capture'));
  assert(violations('raw.raw.txt', '').includes('raw process capture'));
  assert(violations(audit, '/' + 'Users/fake/build').includes('personal home path'));
  assert(violations(audit, 'C:\\Users\\fake\\build').includes('personal home path'));
  assert(violations(audit, '/' + 'private/tmp/build').includes('absolute path in audit'));
  assert(violations(audit, ['thien', 'gbp'].join('')).includes('legacy identity'));
  assert(violations(audit, 'ghp_' + 'x'.repeat(36)).includes('credential-like content'));
  assert(violations(audit, ['10', '20', '30', '40'].join('.')).includes('machine address in audit'));
  console.log('PASS: public-evidence guard self-test');
} else {
  const files = execFileSync('git', ['ls-files', '-z'], { encoding: 'utf8' }).split('\0').filter(Boolean);
  let failed = 0;
  for (const file of files) {
    // Inspect the index that will be committed, even if the working copy has
    // already been edited to remove a staged leak.
    const content = execFileSync('git', ['show', `:${file}`], { maxBuffer: 16 * 1024 * 1024 }).toString('utf8');
    for (const reason of violations(file, content)) {
      // Print a repository-relative filename and category only, never a match.
      console.error(`${file}: blocked ${reason}`);
      failed++;
    }
  }
  if (failed) process.exitCode = 1;
  else console.log('PASS: tracked public evidence contains no blocked content');
}
