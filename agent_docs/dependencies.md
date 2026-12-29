# Dependency review

The record of every external crate the plugin links: what it costs and under which license.
Update it whenever `Cargo.toml` or `Cargo.lock` changes. The licensing rules are under "Licensing" at the end of this file, the dependency budget in
[architecture-plugin.md](architecture-plugin.md) ("Dependency budget").

## Wrapper (`sid-vst3`), reviewed 2026-12-12

Reviewed from the crates.io metadata and the published crate archives, whose SHA-256 sums
matched the registry checksums below. `Cargo.lock` from the first build (2026-12-12, cargo 1.97.0) lists exactly these two
crates with the same checksums.

| Crate              | Version | Kind       | License           | Depends on         | Build script | Native libs | Registry SHA-256 (first 16) |
|--------------------|---------|------------|-------------------|--------------------|--------------|-------------|-----------------------------|
| `vst3`             | 0.3.0   | direct     | MIT OR Apache-2.0 | `com-scrape-types` | none         | none        | `e31e3fe7a6f028de`          |
| `com-scrape-types` | 0.1.1   | transitive | MIT OR Apache-2.0 | nothing            | none         | none        | `5ce183b975b8fc73`          |

Both come from https://github.com/coupler-rs/vst3-rs (`vst3` 0.3.0 is commit `2d86c810`).

Findings:

- The bindings in `vst3` 0.3.0 were generated from VST 3 SDK 3.8.0 (`SDKVersionString` in
  `src/bindings.rs` is `"VST 3.8.0"`), the first MIT-licensed SDK. The headers come from
  the submodule `coupler-rs/vst3_pluginterfaces` at commit `31d6eeba`, whose `LICENSE.txt`
  is MIT, copyright 2025 Steinberg Media Technologies GmbH.
- `bindings.rs` carries no Steinberg copyright notice. `THIRD-PARTY-NOTICES.md` supplies it.
- `LICENSE-MIT` in `vst3` has no copyright line, and `com-scrape-types` ships no license
  file at all. Both crates are therefore used under Apache-2.0, with the author named in
  the notices.
- Neither crate has a build script or links a native library, so the build needs only
  Cargo and the platform linker.
- Size: `vst3` is one 670 kB generated source file. A release build of the milestone 1
  plugin is about 320 kB on Linux x64 and links only libc, libm and libgcc_s.

Budget: one direct external crate, two in total. Within the plan.

## Editor (`baseview`, `softbuffer`), listed 2026-12-12

From `scripts/dep-review.sh --editor` (user-run): `cargo metadata` on a scratch crate with
`baseview` at git commit `a6fd6fff` (the commit the plan links; it calls itself 0.4.2) and
`softbuffer` 0.4.8 with default features. Licenses are the crates' declared fields, not
read from the licence texts. Counts include build-time crates (proc macros, `cc`,
`pkg-config`), which are not linked into the plugin.

| Target                   | Crates | Licenses that appear                                                              |
|--------------------------|--------|-----------------------------------------------------------------------------------|
| x86_64-unknown-linux-gnu | 64     | MIT, Apache-2.0, Zlib, ISC, Unlicense, Unicode-3.0, Apache-2.0 WITH LLVM-exception |
| x86_64-pc-windows-msvc   | 30     | MIT, Apache-2.0, Zlib, Unicode-3.0                                                |
| aarch64-apple-darwin     | 28     | MIT, Apache-2.0, Zlib, Unicode-3.0                                                |
| x86_64-apple-darwin      | 28     | the same                                                                          |

Findings:

- No GPL, LGPL or MPL crate on any target. Every crate is permissive, and every one offers
  MIT or Apache-2.0 except `libloading` (ISC) and `gethostname` (Apache-2.0 only).
- Crates with only MIT, ISC or "Apache-2.0 AND MIT" need their copyright notices in
  `THIRD-PARTY-NOTICES.md` once linked: on Linux `calloop`, `dlib`, `drm*`, `quick-xml`,
  `slab`, `tracing*`, `wayland-*`, `x11-dl`, `xcursor`, `xkbcommon-dl`, `libloading`,
  `dpi`; on macOS `block2`, `objc2`, `objc2-encode`, `objc2-foundation`, `dpi`.
  Written 2026-12-14 from the real tree, see "Notices for the editor" below.
- `unicode-ident` (Unicode-3.0) is a proc-macro dependency, not linked.
- The Linux tree is the expensive one. About half of it comes from `softbuffer`'s default
  features (`kms`, `wayland`, `wayland-dlopen`), which a plugin child window does not
  need: `baseview` is X11-only on Linux. Depend on `softbuffer` with
  `default-features = false` and only `x11` and `x11-dlopen`, then list the tree again.
  Inferred from the feature names; not yet tried.
- `raw-window-handle` resolves to one version (0.6.2) for both crates.
- `baseview` pins `calloop` to `=0.14.4` and `libloading` to 0.8 for its MSRV (1.82).
- Native libraries: `baseview` and `softbuffer` load X11, xcb and xkbcommon at run time
  through `x11-dl`, `dl-libxcb` and `xkbcommon-dl`. Inferred from the feature names; check
  the built module with `ldd` and on a system without them.

Adopted 2026-12-12 in `crates/sid-editor/Cargo.toml`: `baseview` pinned to commit
`a6fd6fff`, `softbuffer` 0.4.8 with only `x11` and `x11-dlopen`, and `raw-window-handle`
0.6.2 as a fourth direct crate (user-approved; already in the tree). With the trimmed
features the Wayland and KMS crates are not compiled on Linux. The table above is the
untrimmed listing: rerun `scripts/dep-review.sh` on the workspace and replace it.

Also adopted 2026-12-12: `keyboard-types` 0.8.3 (MIT OR Apache-2.0, rust-windowing) as a
fifth direct crate of `sid-editor`, user-approved. It was already in the tree through
`baseview`, depends only on `bitflags`, and left `Cargo.lock` crates and checksums
unchanged. Always keep it on the version `baseview` uses, or the key event types stop
matching and the build fails.

Measured on Linux x64 (release, 2026-12-12): the module is 1.2 MB with the editor and
0.4 MB without. `ldd` shows libc, libm and libgcc_s only in both; X11, xcb and xkbcommon
are loaded at run time.

## Notices for the editor, 2026-12-14

`THIRD-PARTY-NOTICES.md` now covers every external crate linked into `sid-vst3` with the editor. The list comes from `cargo tree -p sid-vst3 --target T -e normal --locked` for the four targets, without the proc-macro crates and what only they need (`windows-implement`, `windows-interface`, `syn`, `quote`, `proc-macro2`, `unicode-ident`), which run at build time and are not in the binary.

| Target                   | External crates linked |
|--------------------------|------------------------|
| x86_64-unknown-linux-gnu | 35                     |
| x86_64-pc-windows-msvc   | 21                     |
| aarch64-apple-darwin     | 21                     |
| x86_64-apple-darwin      | 21                     |

- Crates that offer Apache-2.0 are used under it and listed by name and version, grouped by platform. None ships a `NOTICE` file.
- The file was shortened the same day (user: too verbose). The MIT texts of all MIT-only crates and of the VST 3 SDK are word for word the same apart from line breaks and the copyright line (compared by script), so the text appears once with a table of copyright notices.
- Crates without the Apache choice, taken from the crate archives: `calloop`, `dlib`, `slab`, `tracing`, `tracing-core`, `x11-dl`, `xcursor`, `xkbcommon-dl` (MIT), `libloading` (ISC) and the libm part of `dpi` (Apache-2.0 AND MIT).
- `objc2`, `objc2-encode`, `objc2-foundation` and `block2` are MIT only and their crate archives hold no license file. The text is `LICENSE-MIT.txt` from the main branch of `madsmtm/objc2`, read 2026-12-14; the tag `objc2-0.6.5` has only a `LICENSE.md` that names the licenses. That file also says the crates are derived from Apple's SDKs; the notices repeat the statement.
- Always redo the list when `Cargo.lock` changes: versions are written into the notices.
- Not reviewed by a lawyer.

## Web build (`sid-web`), 2026-12-13

No new crate. `sid-web` depends on `sid-params` and on `sid-editor` with `default-features = false`, which leaves out `baseview`, `softbuffer` and `raw-window-handle` and keeps `keyboard-types` and its `bitflags`. Confirmed with `cargo tree -p sid-web --target wasm32-unknown-unknown --offline`: `keyboard-types` 0.8.3 and `bitflags` 2.13.2 are the only external crates. The published `docs/undead_sid.wasm` therefore carries their code, and `THIRD-PARTY-NOTICES.md` lists both since 2026-12-13. The editor's other crates (`baseview`, `softbuffer` and their trees) are listed there since 2026-12-14. The module imports nothing from the page.

## Lab page (`sid-lab`), 2026-12-16

No external crate: `sid-lab` links `sid-core`, `sid-player` (with its `mos6502`), `sid-grains` (the granular engine, for the Grains card, 2026-12-27; it depends on `sid-core` alone) and, for the keyboard (2026-12-20), `sid-params` with its `tune` feature (and so `sid-instrument`), all own code. `docs/sid_lab.wasm` carries nothing else, and the plugin does not link it.

## The tools for an AI assistant (`sid-mcp`), 2026-12-29

No external crate: `sid-mcp` links `sid-params` with its `tune` feature, `sid-draw`, `sid-core` and `sid-player`, all own code, and reads and writes JSON with `sid-player`'s own. Its Node launcher (`undead-sid-mcp.mjs`) uses only what Node has built in: no npm package, no `package.json`. `docs/UndeadSID.mcpb` and `docs/UndeadSID-MCP.zip` carry the launcher, the wasm, the license and `THIRD-PARTY-NOTICES.md`. The bundle's format (MCPB, a zip with a `manifest.json`) is written by `zip`, not by the format's npm tool. The plugin does not link the crate.

## Grains in the plugin (`sid-params`), 2026-12-27

No external crate. `sid-params` now links `sid-grains` and `sid-core` by name, always (before, `sid-core` came with the `tune` feature): own code from the sibling checkout, Apache-2.0, `sid-grains` depending on `sid-core` alone. So the plugin, the standalone, the web page's wasm and the lab's all carry the granular engine. `Cargo.lock` gains no package from outside. `scripts/dep-review.sh` has not been run since.

## Tune loading (`sid-params` feature `tune`), 2026-12-13

No external crate. The feature links `sid-player` and its `mos6502` core from the sibling checkout (own code, Apache-2.0, zero dependencies) into the plugin's editor build, the standalone player and the web page's wasm. The plugin built with `--no-default-features` does not link them. `sid-standalone` also links `specmetric` for the `--wav` comparison. `sid-params` with `tune` links `sid-instrument` directly as well, for the program types, and since 2026-12-14 names `sid-core` (already linked through `sid-instrument`; own code, zero dependencies) to render a tune's sampled sound for the export. `Cargo.lock` gained that one edge and no crate.

## Licensing

The `vst3` and SDK rows were confirmed against the published sources on 2026-12-12; the
record is in this file. The `baseview` and `softbuffer` rows are
still from web search results only.

| Piece                 | License                      | Note                                                   |
| --------------------- | ---------------------------- | ------------------------------------------------------ |
| VST 3 SDK (Steinberg) | MIT since 3.8 (October 2025) | Earlier versions were GPLv3 or Steinberg-proprietary   |
| `vst3` (vst3-rs)      | MIT OR Apache-2.0            | Bindings ship in the crate from 0.3.0                  |
| `baseview`            | MIT OR Apache-2.0            |                                                        |
| `softbuffer`          | MIT OR Apache-2.0            |                                                        |

All four are compatible with this project's Apache-2.0 license.

- Always use `vst3` 0.3.0 or later. From that version the build needs neither the Steinberg SDK nor libclang.
- Never use `vst3-sys` (RustAudio). It is a different crate and is GPLv3.
- Always confirm that the bindings in the pinned `vst3` version were generated from SDK 3.8 or later. `vst3` 0.3.0 was generated from 3.8.0.
- Never put "VST" in the product or company name. Using the name or logo is optional under MIT, but any use must follow Steinberg's usage guidelines. "VST3" as a format description is fine.
- Always ship a third-party notices file with the copyright notices of the SDK bindings and every linked crate. MIT requires it.
- The transitive dependencies of `baseview` and `softbuffer` were listed on 2026-12-12: no GPL, LGPL or MPL crate on any target. See this file for the counts and the notices still to write.

## The standalone's window title, class and icon (`x11rb`), 2026-12-27

`sid-editor` depends on `x11rb` 0.13.2 directly, on Linux only and behind feature `window`, with no feature of its own asked for (user, 2026-12-27). It was in the tree already through `baseview` and `softbuffer` at that version: `Cargo.lock` gained one line, the name under `sid-editor`, and no crate. License MIT OR Apache-2.0.

- Why: `baseview` sets `WM_NAME` alone. GNOME under Wayland showed the standalone's window with no title (user, `xprop`: `_NET_WM_NAME` and `WM_CLASS` not found).
- `name_window` in `crates/sid-editor/src/open.rs` sets `_NET_WM_NAME`, `WM_CLASS` ("undead-sid", "UndeadSID") and `_NET_WM_ICON` (the panel's logo at 30, 60 and 120 pixels, `panel::logo_icon`) over a connection of its own, for the standalone only. The plugin's window is a child of the host's and is left alone.
- GNOME showed the title after this but not the icon (user, 2026-12-27): it takes the icon from the desktop entry whose `StartupWMClass` is the window's class. `scripts/install-desktop.sh` (user-run) writes one for the user, with `docs/logo.svg` as the icon.
- Always keep it on the version `baseview` uses, so that it stays one crate.
- Not checked by an agent: the window is the user's to look at.
