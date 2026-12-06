# For an AI assistant working with this repository

TestCraft runs keyword-driven tests on boards, in CI and on the production jig, judges measured values against their
limits and keeps every run under the unit's own chip id. The person's assistant writes the suites and libraries and
reads the failures; the tool runs them the same way every time and keeps the record.

## Read first

1. [README.md](README.md): what it is and the commands.
2. [docs/suites.md](docs/suites.md): the suite format, the built-in keywords and the library protocol.
3. [docs/plan.md](docs/plan.md): where it is going, and the rule behind each part.
4. [skill/testcraft/SKILL.md](skill/testcraft/SKILL.md): how to drive the command for a person.
5. `testcraft help`: every command, always up to date with the code.

## Build and check

```sh
sh rakenna.sh ci        # build, tests, clippy, the example suite run passing and failing
```

## Rules

- The engine has no dependencies (Rust's standard library only).
- The reason travels to the end: a failure names the value, the limit and where it came from, in the result, the
  pages, junit.xml and the history. Never a bare true or false.
- A unit's history is never pruned or rewritten.
- No code, text or format definitions copied from other test tools. Compatibility with their output formats is
  written from public descriptions, in our own code.
