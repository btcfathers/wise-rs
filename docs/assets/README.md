# WISE logo standard — 2027-01-01

`wise-logo.svg` is the approved canonical file, preserved byte for byte.
SHA-256: `10c5b45d952017f24982f4189b8e5d8517d0ede1cfddd34319bc4379ba989201`.

- ViewBox: `0 0 246 102`; always preserve the `246:102` aspect ratio.
- Primary lettering: teal `#005B58`; orange accent: `#FF903D`.
- Light background: use the canonical teal lettering and orange accent.
- Dark/teal background: use white `#FFFFFF` lettering, keeping the orange
  accent. `ui/wise-inverse.svg` changes only the teal fill/stroke to white.
- Do not redraw, substitute a font, stretch, recolor, or change letter spacing.
  The inverse and app icon are the only color variants described here.
- App icon: the canonical W and orange accent on a rounded teal background.
  The W is white for contrast; the accent retains its original shape and color.

## Rebuild app icons on macOS

From the repository root, run:

```sh
swift scripts/generate-logo-icons.swift
```

The script uses macOS AppKit to render the first two paths directly from the
canonical SVG. It scales the entire mark uniformly from its `134×96` bounds,
centers it with 16% horizontal safe margins, and places it on a `1024×1024`
teal square with a 224px corner radius and transparent corners. No path is
redrawn or adjusted for small sizes.

Native `sips` downsamples the master PNG; `iconutil` creates the ICNS from a
standard iconset (16–1024px). The script writes a Windows ICO directory with
32-bit PNG entries at 16/24/32/40/48/64/128/256px. Outputs:

- `src-tauri/icons/icon.png` — 1024px master.
- `src-tauri/icons/icon.icns` — macOS icon family.
- `src-tauri/icons/icon.ico` — Windows icon family.

Intermediate files and a contact sheet stay in ignored `.local-logs/logo-icons/`.
The sheet renders the horizontal logo and inverse at 246/148/96/64px and the
app icon at 64/40/32/16px. Review at native pixel size. At 16px the orange
accent is necessarily tiny; use the larger icon when more detail is needed.

Verification: `node --test ui/logo.test.cjs` checks the pinned canonical
checksum, inverse, README reference, image aspect declarations and PNG size.
