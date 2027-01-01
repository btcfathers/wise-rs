# Logo standard — verification

Scope: approved WISE branding only, on `codex/logo-standard` from `ac11c42`.
No merge to main and no changes to another worktree.

## Verified PASS

- `node --test ui/logo.test.cjs`: baseline **0/6 passed, 6 failed** before
  asset changes; see `FAIL.md` for reviewed failure categories.
- `node --test ui/*.test.cjs`: **111 passed, 0 failed**, including all six
  logo checks.
- `cargo test --workspace`: **284 passed, 0 failed**, including cost arithmetic;
  no ignored tests. Empty binary/doc-test targets also passed.
- `swift scripts/generate-logo-icons.swift`: generated the 1024px PNG, ICNS,
  eight-size ICO and ignored contact sheet with native macOS tools.
- Canonical archive and normal UI logo both match approved SHA-256
  `10c5b45d952017f24982f4189b8e5d8517d0ede1cfddd34319bc4379ba989201`.
  Inverse is exactly the canonical SVG with teal replaced by white.
- PNG inspection in a browser canvas confirmed teal `#005B58`, orange
  `#FF903D`, white W and fully transparent corner pixels.
- ICO directory inspection confirmed valid 32-bit PNG payloads at
  16/24/32/40/48/64/128/256px; ICNS recognized as a macOS icon family.

## Visual review PASS

- Inspected a native-size contact sheet with normal and inverse horizontal
  logos at **246/148/96/64px**. Shape, spacing and proportions preserved;
  lettering remains recognizable at 64px, with less detail expected.
- Inspected app icons at **64/40/32/16px**. W, rounded teal background and
  orange accent remain identifiable; the accent is very small at 16px.
  No small-size redrawing or altered mark geometry.
- Static browser inspection of the setup screen and sidebar/topbar at
  1200×863, 960×680 and minimum desktop 720×520: logo has no stretch or
  clipping. Existing CSS renders it at about 148×61.36px with automatic
  height. Both HTML declarations use 246×102. Topbar contains no logo.
- Light setup surface is white; sidebar is teal with white inverse lettering.
  Dark color-scheme emulation preserves these explicit surface colors.
  Teal/white contrast is **7.96:1**; orange/teal is **3.53:1**.

## Limits

Browser checks inspected layout without business data or a live backend.
They do not establish selling, sync, printer or installed-platform runtime
behavior. Windows/Linux installer execution and macOS signing are outside
this branding check. Exact-head CI results are reported with the pushed
commit in the completion report; they are not inferred from another branch.

Only this manually reviewed summary is public. Raw process output and the
render contact sheet remain ignored.
