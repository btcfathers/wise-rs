# Logo standard — baseline FAIL

Base revision: `ac11c42`. Only the new logo regression test was added before
running the baseline; application assets and documentation were unchanged.

Command: `node --test ui/logo.test.cjs`.

Result: **6 tests, 0 passed, 6 failed** (expected).

- Canonical archive was absent.
- UI logo checksum differed from the approved file; old viewBox was `425×102`.
- Inverse could not match the absent canonical archive; its old viewBox was
  also `425×102`.
- README lacked the centered canonical logo reference.
- App PNG was `256×256`, rather than `1024×1024`.
- Both UI images declared `148×36`, rather than the canonical aspect ratio.

This is a manually reviewed summary. Raw test output remains ignored.
