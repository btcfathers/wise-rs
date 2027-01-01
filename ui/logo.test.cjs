const {test} = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {createHash} = require('node:crypto');
const path = require('node:path');

const root = path.join(__dirname, '..');
const read = file => readFileSync(path.join(root, file));
const checksum = data => createHash('sha256').update(data).digest('hex');
const canonicalHash = '10c5b45d952017f24982f4189b8e5d8517d0ede1cfddd34319bc4379ba989201';

test('archived logo preserves the approved canonical bytes', () => {
  assert.equal(checksum(read('docs/assets/wise-logo.svg')), canonicalHash);
});

test('UI logo preserves the canonical bytes, viewBox and palette', () => {
  const svg = read('ui/wise.svg');
  assert.equal(checksum(svg), canonicalHash);
  assert.match(svg.toString(), /viewBox="0 0 246 102"/);
  assert.deepEqual([...new Set(svg.toString().match(/#[\dA-F]{6}/g))].sort(), ['#005B58', '#FF903D']);
});

test('inverse changes only teal to white and preserves the orange accent', () => {
  const canonical = read('docs/assets/wise-logo.svg').toString();
  const inverse = read('ui/wise-inverse.svg').toString();
  assert.equal(inverse, canonical.replaceAll('#005B58', '#FFFFFF'));
  assert.match(inverse, /#FFFFFF/);
  assert.match(inverse, /#FF903D/);
  assert.doesNotMatch(inverse, /#005B58/);
});

test('README opens with the centered canonical logo', () => {
  assert.match(read('README.md').toString(), /^<p align="center">\s*<img src="docs\/assets\/wise-logo.svg" alt="WISE" width="246">\s*<\/p>/);
});

test('app icon is a 1024 square PNG', () => {
  const png = read('src-tauri/icons/icon.png');
  assert.equal(png.subarray(0, 8).toString('hex'), '89504e470d0a1a0a');
  assert.equal(png.subarray(12, 16).toString(), 'IHDR');
  assert.equal(png.readUInt32BE(16), 1024);
  assert.equal(png.readUInt32BE(20), 1024);
});

test('setup and sidebar logos declare the canonical aspect ratio', () => {
  const images = [...read('ui/index.html').toString().matchAll(/<img\b[^>]*src="\.\/wise(?:-inverse)?\.svg"[^>]*>/g)];
  assert.equal(images.length, 2);
  for (const [tag] of images) {
    assert.match(tag, /width="246"/);
    assert.match(tag, /height="102"/);
    assert.match(tag, /alt="WISE"/);
  }
});
