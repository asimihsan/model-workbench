# Model Workbench contributor guidance

## File size and design review

Run `mise run check-lines` when adding or editing code. To focus on a
directory or file, pass its repository-relative path to the task.
Without Mise, run `python3 scripts/check_lines.py` from the checkout root.

A new or changed hand-maintained source file at **500 physical lines or
longer** needs an independent design review before landing. Consider the
responsibilities it owns, dependency direction, crate and module
boundaries, file layout, visibility and APIs. Propose a cohesive split
when it improves the design, and preserve behavior with the relevant
tests. If keeping the file together makes the design easier to maintain,
record why in the review. The checker reports candidates and does not
impose a hard size limit or require splitting untouched files.

The scan includes tracked and unignored new source, scripts, tests,
models, and build and workflow configuration. It skips deleted files,
symlinks, prose, vendored and generated material, and dependency locks.
Blank lines, comments, and a final line without a newline all count.

## CI tasks

Give reusable checks, measurements, and evidence verification an executable
task in `mise-tasks/` with `#MISE` metadata. Invoke that task from a named
Forgejo step so contributors can run the same command locally. Keep runner
selection, credentials, checkout verification, and artifact retention in the
workflow. Pass revisions, budgets, and evidence paths explicitly when the
task needs them. Keep existing task names and behavior during migrations.
