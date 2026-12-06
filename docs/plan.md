# Plan

TestCraft is the test runner of the Hardcraft family: PCBCraft makes the board and its test points, the jig holds it
on probes, TestCraft runs the test, SourceCraft knows its parts. The same suite tests the board in CI while it is
developed and on the jig when it is built.

## Rules behind it

- **One suite, two places.** CI and production run the same text; stages choose tests, never a second copy.
- **The test belongs to the firmware.** The suite is kept with the application it tests and changes with it. A
  unit's result counts only for the application it was tested with.
- **The reason travels to the end.** Value, limit, unit and why, from the library to the page, junit.xml and the
  history. Never a bare pass or fail.
- **Everything measured is kept.** A failed check does not stop the test; the history is never pruned.
- **The unit is known by its chip.** The MCU's own unique id, so a board that failed once is known when it comes
  back.
- **Any language for keywords.** Libraries are programs behind a line protocol, so jig firmware tools, instrument
  drivers and scripts serve alike.
- **Your data, your database.** Plain files by default; where the history goes after that is the user's choice.

## Lessons from keyword-driven testing

Where writing suites for an existing keyword-driven framework turned into a fight, and the answer here:

- **One kind of variable.** No separate signs for scalars, lists and dictionaries: `${name}` only. A value is text or
  JSON, and a part of it is reached by its path, `${reply.vdd}`, `${frames.0}`.
- **A keyword is called by the name its library gives.** No rewriting between `Read Voltage`, `read_voltage` and
  `readVoltage`, no matching that ignores case or spaces. The library lists its keywords and their arguments, so
  `testcraft check` finds a misspelt keyword before anything is run.
- **A clear line between the suite and the library.** The suite says what is tested, in what order, and the limits:
  data a person reviews. Anything that computes (loops, conditions, parsing, list and dictionary handling) belongs in
  a library, in a real programming language. If a step needs an `if` or a `for`, it is a keyword.
- **No collection operations in the suite.** Lists and dictionaries are built and taken apart in the library; the
  suite only reads a field with its path.
- **Errors say where.** A wrong suite is told by line and cell before the run; a failed step names the value, the
  limit and the library's own words.

## Moving from Robot Framework, and staying with it

Three ways, chosen per suite and per library, not once for a whole organisation:

1. **Port.** `testcraft port SUITE.robot` turns what converts mechanically (settings, test cases, keyword calls,
   variables, tags, setup and teardown) into a TestCraft suite and lists, by line, what needs judgement: logic in the
   suite moved into a library, list and dictionary handling, checks that were assertions without a limit. The
   judgement is the work of the user's assistant with the TestCraft skill; the command does the mechanical part and
   says what is left. Python keyword libraries may be ported to any language, Rust included, or kept (2).
2. **Run alongside.** A library that cannot or may not be ported (an instrument vendor's Python package, a company
   rule) stays as it is: the Python bridge serves it to TestCraft over the line protocol, and `.robot` suites run
   as they are (TC-12).
3. **Stay with Robot Framework, keep the record.** Where the policy is to run Robot Framework, TestCraft still adds
   what it is for: `testcraft import output.xml --unit ID` takes a Robot run into the unit's history and the
   TestCraft pages, and a small Robot library gives Robot suites TestCraft's `check` with limits and reasons and the
   unit's identity.

## Done (0.0.1)

Suites with settings, setup, tests, teardown, tags and options; variables and inputs; built-in keywords; libraries
over JSON lines; checks with range, at-least, at-most, equal and not-equal limits; stages; report.html, log.html,
junit.xml, output.json; history per organisation with the verdict per unit and application.

## Next

1. **Library timeouts** and a library's own setup (`library jig  CMD  timeout 10`); a hung jig must fail the step,
   not the run.
2. **Retries for flaky links** (`check .. retry 3`), kept visible: the report shows every attempt.
3. **Burn-in**: a test that repeats for a time (`repeat 2 h every 30 s`) with the values as a series in the log and
   min / max / spread checks.
4. **User keywords** written in the suite itself, and resource files shared between suites.
5. **Output compatible with existing tools**: Robot Framework's output.xml, so its report tools and CI plugins
   read TestCraft runs, written from the public description in our own code.
6. **Series and trends**: a measurement over many units (spread, drift by date or station) from the history, in the
   report.
7. **Libraries for the family**: BusCraft instruments (VISA-style), the jig tester's capabilities, programmers
   (flash and read back), label printing after a pass.
8. **Parallel stations**: several jigs on one machine, each with its own library processes.
9. **A web view** of the history: units, failures, the last runs per station.
