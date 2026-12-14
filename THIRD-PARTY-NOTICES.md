# Third-party notices

UndeadSID is licensed under the Apache License 2.0 (see `LICENSE`). The plugin binary and
the web page's `docs/undead_sid.wasm` also contain the following third-party code. The
plugin's editor links different crates on each platform. The wasm contains only
`keyboard-types`, `bitflags` and the Rust standard library.

## Used under the Apache License 2.0

Each of these offers the Apache License 2.0, alone or as one of several choices, and is
used here under it. The text is in `LICENSE`. None of them ships a `NOTICE` file.

- Every build: the Rust standard library (https://github.com/rust-lang/rust, The Rust
  Project Contributors).
- Every plugin build: vst3 0.3.0 and com-scrape-types 0.1.1 (Micah Johnston,
  https://github.com/coupler-rs/vst3-rs), baseview 0.4.2, bitflags 2.13.2, keyboard-types 0.8.3, pin-project-lite 0.2.19,
  raw-window-handle 0.6.2, softbuffer 0.4.8.
  baseview is built from commit `a6fd6fff` of https://github.com/RustAudio/baseview.
- Linux and macOS: libc 0.2.191.
- Linux only: as-raw-xcb-connection 1.0.1, bytemuck 1.25.2, cfg-if 1.0.5, ctor 0.10.1, fastrand
  2.5.0, gethostname 1.1.0, linux-raw-sys 0.12.1, log 0.4.35, once_cell 1.21.4,
  percent-encoding 2.3.2, polling 3.12.0, rustix 1.1.6, tiny-xlib 0.2.5, x11rb 0.13.2,
  x11rb-protocol 0.13.2, xkeysym 0.2.1.
- Windows only: windows 0.62.2, windows-collections 0.3.2, windows-core 0.62.2, windows-future 0.3.2,
  windows-link 0.2.1, windows-numerics 0.3.1, windows-result 0.4.1, windows-strings
  0.5.1, windows-sys 0.61.2, windows-threading 0.2.1.
  All by Microsoft Corporation, https://github.com/microsoft/windows-rs.
- macOS only: dispatch2 0.3.1, objc2-app-kit 0.3.2, objc2-core-foundation 0.3.2, objc2-core-graphics
  0.3.2, objc2-quartz-core 0.3.2.

All but baseview are published on https://crates.io under these names and versions.

## Used under the MIT license

| Component                                                             | In the build for  | Copyright notice                                                   |
|-----------------------------------------------------------------------|-------------------|--------------------------------------------------------------------|
| VST 3 SDK interface definitions (pluginterfaces 3.8.0)                | all, not the wasm | Copyright (c) 2025, Steinberg Media Technologies GmbH              |
| calloop 0.14.4                                                        | Linux             | Copyright (c) 2018 Victor Berger                                   |
| dlib 0.5.3                                                            | Linux             | Copyright (c) 2015 Victor Berger                                   |
| slab 0.4.12                                                           | Linux             | Copyright (c) 2019 Carl Lerche                                     |
| x11-dl 2.21.0                                                         | Linux             | none in its license file; authors: daggerbot, Erle Pereira, AltF02 |
| xcursor 0.3.12                                                        | Linux             | Copyright (c) 2020 Samuele Esposito                                |
| xkbcommon-dl 0.4.2                                                    | Linux             | Copyright (c) 2023 Kirill Chibisov                                 |
| tracing 0.1.44, tracing-core 0.1.37                                   | all, not the wasm | Copyright (c) 2019 Tokio Contributors                              |
| objc2 0.6.5, objc2-encode 4.1.0, objc2-foundation 0.3.2, block2 0.6.2 | macOS             | Copyright 2026 Mads Marquart                                       |
| dpi 0.1.2, the part taken from rust-lang/libm                         | all, not the wasm | see below                                                          |

The bindings in the `vst3` crate are generated from the VST 3 SDK headers
(https://github.com/steinbergmedia/vst3_pluginterfaces). The objc2 crates
(https://github.com/madsmtm/objc2) carry no license file; their notice is from that
repository, which also states that the crates are derived from the Apple SDKs shipped
with Xcode (license: https://www.apple.com/legal/sla/docs/xcode.pdf).

```
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

The copyright notices of the libm code in dpi (the rest of dpi is under the Apache
License 2.0):

```
This Rust library contains the following copyrights:

    Copyright (c) 2018 Jorge Aparicio

Portions of this software are derived from third-party works licensed under
terms compatible with the above MIT license:

* musl libc https://www.musl-libc.org/. This library contains the following
  copyright:

      Copyright © 2005-2020 Rich Felker, et al.

* The CORE-MATH project https://core-math.gitlabpages.inria.fr/. CORE-MATH
  routines are available under the MIT license on a per-file basis.

The musl libc COPYRIGHT file also includes the following notice relevant to
math portions of the library:

------------------------------------------------------------------------------
Much of the math library code (src/math/* and src/complex/*) is
Copyright © 1993,2004 Sun Microsystems or
Copyright © 2003-2011 David Schultz or
Copyright © 2003-2009 Steven G. Kargl or
Copyright © 2003-2009 Bruce D. Evans or
Copyright © 2008 Stephen L. Moshier or
Copyright © 2017-2018 Arm Limited
and labelled as such in comments in the individual source files. All
have been licensed under extremely permissive terms.
------------------------------------------------------------------------------
```

## Used under the ISC license

libloading 0.8.9, in the Linux build. https://github.com/nagisa/rust_libloading

```
Copyright © 2015, Simonas Kazlauskas

Permission to use, copy, modify, and/or distribute this software for any purpose with or without
fee is hereby granted, provided that the above copyright notice and this permission notice appear
in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

## Trademark

VST is a registered trademark of Steinberg Media Technologies GmbH.
