# Third-party notices

UndeadSID is licensed under the Apache License 2.0 (see `LICENSE`). The plugin binary and
the web page's `docs/undead_sid.wasm` also contain the following third-party code. Each
section says which of the two it applies to when it is not both.

## vst3 0.3.0 and com-scrape-types 0.1.1

Rust bindings for the VST 3 API and their support code.
Source: https://github.com/coupler-rs/vst3-rs
Author: Micah Johnston
License: MIT OR Apache-2.0. Used here under the Apache License 2.0, the text in `LICENSE`.

## VST 3 SDK interface definitions (pluginterfaces 3.8.0)

The bindings in the `vst3` crate are generated from the VST 3 SDK headers.
Source: https://github.com/steinbergmedia/vst3_pluginterfaces

```
MIT License

Copyright (c) 2025, Steinberg Media Technologies GmbH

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

## keyboard-types 0.8.3

Names for the keys of a computer keyboard. In the web page's wasm, which uses them for
its computer-keyboard piano. Not yet a complete notice for the plugin's editor, whose
other crates are still to be listed.
Source: https://github.com/rust-windowing/keyboard-types
Copyright: (c) 2017 Pyfisch
License: MIT OR Apache-2.0. Used here under the Apache License 2.0, the text in `LICENSE`.

## bitflags 2.13.2

Used by keyboard-types. In the web page's wasm.
Source: https://github.com/bitflags/bitflags
Copyright: (c) 2014 The Rust Project Developers
License: MIT OR Apache-2.0. Used here under the Apache License 2.0, the text in `LICENSE`.

## Rust standard library

Parts of the Rust standard library are linked into the binary.
Source: https://github.com/rust-lang/rust
Copyright: The Rust Project Contributors
License: MIT OR Apache-2.0. Used here under the Apache License 2.0, the text in `LICENSE`.

## Trademark

VST is a registered trademark of Steinberg Media Technologies GmbH.
