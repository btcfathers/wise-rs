# WISE packaging and updates

Task 12 enables the Tauri bundle targets already declared in
`src-tauri/tauri.conf.json` (`all`). CI builds the application and its native
installer bundle on Windows, macOS and Linux; it does not publish artifacts.

The macOS build is unsigned in v1. Internal users must expect a Gatekeeper
warning on first open and use the normal macOS approval flow. Code signing and
notarization are deliberately not configured until an Apple Developer account
and owner approval exist.

Update checking consumes an owner-supplied manifest through the application
command. It only reports version/protocol compatibility and never replaces the
running application or database. The owner still needs to choose the update
host, release publication process, signing key, and signed-artifact policy
before a public updater can be enabled.
