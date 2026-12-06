# Results

One JSON per run. Filenames are `<task>-<harness>-<revision>.json`.

Fields follow the runner contract in `benchmarks/README.md`. A result is raw
evidence: it does not claim success. Check the task's `success_evidence` against
the final page/answer and keep the run even when it fails, especially when it
shows a safety stop or a product gap.
