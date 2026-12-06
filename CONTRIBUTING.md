# Contributing

Contributions are welcome: keyword libraries for jigs and instruments, example suites, fixes, reports.

## Original work only

Everything here is original work, written by you or by your AI assistant, under the licences in
[README.md](README.md#licences). Nothing copyrighted by someone else is added, even in part: no manuals or
datasheets, no code, text or schemas from other test tools. Facts (an instrument's commands, a format's fields) are
written in your own words, with the source as a reference.

## Code

- The engine has no dependencies and stays that way.
- `sh rakenna.sh ci` (build, tests, clippy, the example suite passing and failing) must pass.
- Every source file starts with an SPDX licence identifier, `// SPDX-License-Identifier: Apache-2.0`.
