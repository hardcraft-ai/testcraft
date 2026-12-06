# Benches, the queue and the history page

A bench is what a run holds whole: the board, its instruments and whatever is wired to it. Two runs must never
meet on one bench, whoever starts them: a CI job, a person at the bench, a page, an AI assistant. TestCraft keeps
one queue for all of them, and a page where everyone sees what runs now, what waits and what was run.

## The queue's settings

`<org>/queue.json` (beside the history, `~/TestCraft/<org>/`) names the benches and the kinds of run:

```json
{
  "benches": [
    {"name": "node-bench", "title": "Sensor node bench", "fixed": ["board", "supply", "radio gateway"]}
  ],
  "kinds": [
    {"id": "node-full", "bench": "node-bench", "agent": "lab-pc",
     "title": "Build, flash and the production suite",
     "doc": "What CI does, by hand: the ref built and flashed, then sensor-node.tc. Five minutes.",
     "repo": "https://git.example.com/lab/sensor-node.git", "ref": "main",
     "stages": ["merge", "production", "burn-in"],
     "command": "make flash && testcraft run tests/sensor-node.tc --stage ${TC_STAGE:-merge} --no-history --out $TC_OUT/node"}
  ]
}
```

A kind of run is chosen from a list, never typed: the page cannot run anything the settings do not name. Its
command runs with `sh -c` in a checkout of `repo` at the ref asked (`ref` when none), with TC_JOB, TC_ROUND,
TC_ROUNDS, TC_REF, TC_STAGE, TC_OUT, TC_BENCH and TC_AGENT set. Every `output.json` it leaves under `$TC_OUT`
goes into the history with the queue's job and who asked for it.

## Resources

A bench is more than its board: a probe, a serial port, a camera, a meter. Something outside the queue (a
lab's own tools, a background job that polls every probe it sees) must not take them while a run has them. Name
them in `resources`, each with the command that holds it:

```json
{
  "resources": [
    {"name": "probe", "what": "SWD probe 50115190", "bench": "node-bench",
     "hold": "lab-reserve --hold probe:50115190", "env": {"PROBE_SN": "50115190"}},
    {"name": "uart", "what": "the node's console", "bench": "node-bench", "hold": "lab-reserve --hold tty:FT1234"},
    {"name": "scope", "what": "the four-channel scope", "hold": "lab-reserve --hold scope:CN5108"}
  ],
  "kinds": [
    {"id": "node-power", "bench": "node-bench", "needs": ["scope"], "...": "..."}
  ]
}
```

- **Fixed to a bench** (`bench` given): the queue holds it for the bench all the time it runs, so nothing else
  takes it between runs either. Every run on the bench waits until the bench's resources are held.
- **Shared** (no `bench`): held for one run at a time, the run that needs it (a kind's `needs`, a hold's
  `--needs scope`). The first job in line that needs it gets it; it is let go when the run ends.
- **The hold command** is the lab's own: TestCraft does not know how a probe is reserved. It runs with `sh -c`
  (TC_RES_NAME, TC_BENCH, TC_RES_FOR, and TC_JOB for a run) and must print a line starting with `held` once it
  has the resource, then keep running. The queue stops it (its whole process group, SIGTERM) to let go; the
  command should also let go when its standard input closes (the queue has gone). If it ends by itself the
  resource is not held, the page shows its last line, and it is started again after 15 s. A resource with no
  `hold` is only named.
- **A run that has them** gets `TC_RES_<NAME>` (what it is) and each resource's `env`.

## The programs

```sh
testcraft queue serve --listen 0.0.0.0:3095 --web-from 10.0.0.25     # the queue (its token: <org>/queue-token)
testcraft agent --name lab-pc --server http://queue-host:3095 --token-file queue-token   # runs the kinds for lab-pc
testcraft hold --bench node-bench --what "CI #79" -- sh ci/run.sh     # waits its turn, runs, lets go
testcraft web site/                                                    # the history as pages
```

- **A run from the page**: a kind, a ref, a stage, how many rounds (or until stopped), a pause between them,
  whether to stop at the first failure. A series keeps its place: with no pause its rounds follow each other;
  with a pause, other work may use the bench in between.
- **A hold**: a CI job or a person runs their own command when the bench is theirs. The bench is let go when the
  command ends, or when the hold has not been heard from for 90 s (a crashed job does not keep a bench).
- **Stop**: from the page, a waiting job is removed and a running one is stopped with everything it started.

## Behind a login

The queue trusts a person's name only from the web server in front of it (`--web-from`), which does the login
and passes the name as `X-Authentik-Username` (or `X-Remote-User`); a page from another site cannot post to it.
Programs give the queue's token. Serve the pages of `testcraft web` and pass `/api/` to the queue; or, for a
bench with no web server, `testcraft queue serve --site site/` serves both.
