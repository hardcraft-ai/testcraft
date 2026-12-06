# SPDX-License-Identifier: Apache-2.0
"""TestCraft's Python bridge: any Python module or class as a keyword library.

    testcraft py MODULE[:CLASS] [ARG..]     (the binary runs this with python3, or --python PATH)

One JSON line in per call, one JSON line out (docs/suites.md "Libraries"). A keyword is called by its Python
name exactly: `read_memory`, never "Read Memory". Arguments come as text; one that reads as JSON (a number, a
list, true, null) or as a 0x number is passed as that value, `name=value` goes by name when the function has
such a parameter. What the keyword prints goes to the log; an exception fails the step with its type and text.
`describe` lists the keywords with their parameters and first line of documentation.
"""
import inspect
import io
import json
import os
import sys
import traceback


def value(text):
    if not isinstance(text, str):
        return text
    t = text.strip()
    if t.lower().startswith(("0x", "-0x")):
        try:
            return int(t, 16)
        except ValueError:
            return text
    try:
        return json.loads(t)
    except ValueError:
        return text


def main():
    spec, init = sys.argv[1], sys.argv[2:]
    sys.path.insert(0, os.getcwd())
    modname, _, cls = spec.partition(":")
    out = sys.stdout
    sys.stdout = sys.stderr  # nothing printed while loading may reach the protocol
    module = __import__(modname, fromlist=["*"])
    target = getattr(module, cls)(*[value(a) for a in init]) if cls else module

    def keywords():
        for name in dir(target):
            if name.startswith("_"):
                continue
            f = getattr(target, name)
            if callable(f) and not inspect.isclass(f):
                yield name, f

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        call = json.loads(line)
        kw, args = call.get("keyword", ""), call.get("args", [])
        log = io.StringIO()
        sys.stdout = log
        try:
            if kw == "describe" and not hasattr(target, "describe"):
                ans = {"value": [
                    {"keyword": n, "args": str(inspect.signature(f)) if not isinstance(f, type(len)) else "(...)",
                     "doc": (inspect.getdoc(f) or "").split("\n")[0]}
                    for n, f in keywords()]}
            else:
                f = getattr(target, kw, None) if not kw.startswith("_") else None
                if f is None or not callable(f):
                    raise LookupError(f"no keyword {kw} in {spec} (testcraft py {spec}: describe lists them)")
                try:
                    params = inspect.signature(f).parameters
                except (TypeError, ValueError):
                    params = {}
                pos, named = [], {}
                for a in args:
                    k, eq, v = a.partition("=")
                    if eq and k in params:
                        named[k] = value(v)
                    else:
                        pos.append(value(a))
                r = f(*pos, **named)
                if r is None:
                    ans = {}
                elif isinstance(r, str):
                    ans = {"value": r}
                else:
                    ans = {"value": json.loads(json.dumps(r, default=str))}
        except Exception as e:  # the step fails with the reason; the bridge goes on
            tb = traceback.extract_tb(e.__traceback__)
            tb = [t for t in tb if not t.filename.startswith("<")]
            where = f" ({os.path.basename(tb[-1].filename)}:{tb[-1].lineno})" if tb else ""
            ans = {"error": f"{type(e).__name__}: {e}{where}"}
        finally:
            sys.stdout = sys.stderr
        printed = log.getvalue().rstrip("\n")
        if printed:
            ans["log"] = printed.split("\n")
        out.write(json.dumps(ans) + "\n")
        out.flush()


if __name__ == "__main__":
    main()
