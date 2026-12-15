"""Run a fixed Native model migration panel. Raw logs must stay private."""
from argparse import Namespace
from functools import partial
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess

import catalog_behavior as catalog
import catalog_chromium as forms
import dispatch_feedback as feedback


VERSION = "native-model-panel/v1"
CASES = {"route": ("read", "edit"), "forms": ("profile", "shelf"),
         "feedback": ("event:stored", "event:dropped", "shelf:stored", "shelf:dropped")}


def fingerprint(args):
    def command(*cmd):
        return subprocess.check_output(cmd, text=True).strip()

    sources = ("catalog_behavior", "catalog_chromium", "dispatch_feedback", "catalog_relay",
               "name_probe", "model_probe")
    return dict(schema=VERSION, models=args.models, repeats=args.repeats, workers=args.workers,
                revision=command("git", "rev-parse", "HEAD"),
                binary=sha256(args.binary.read_bytes()).hexdigest(),
                scripts={s: sha256(Path(__file__).with_name(s + ".py").read_bytes()).hexdigest()
                         for s in sources},
                host=command("opencode", "--version"),
                browser=command(os.getenv("BROWSER_STATE_CHROMIUM", "chromium"), "--version"),
                tools=forms.preflight(args.binary)["tools/list"]["result"]["tools"])


def run(args):
    args.binary = args.binary.resolve()
    root = args.root.resolve()
    root.mkdir(mode=0o700)
    pin = fingerprint(args)
    (root / "panel.json").write_text(json.dumps(pin))

    def block(name):
        return Namespace(**(vars(args) | {"root": root / name}))

    catalog.experiment(block("route"), CASES["route"], catalog.route, ("native",))
    runner = partial(forms.run, binary=args.binary, responses=forms.preflight(args.binary))
    catalog.experiment(block("forms"), CASES["forms"], runner, ("native",))
    feedback.experiment(block("feedback"), ("original",))
    if fingerprint(args) != pin:
        raise ValueError("environment changed during panel")
    (root / "complete.json").write_text(json.dumps(pin))


if __name__ == "__main__":
    parser = catalog.common_parser(__doc__)
    parser.set_defaults(repeats=3, workers=2)
    args = parser.parse_args()
    if len(args.models) != 2 or len(set(args.models)) != 2 or args.repeats < 1 or args.workers < 1:
        parser.error("provide baseline and distinct candidate, positive repeats and workers")
    run(args)
