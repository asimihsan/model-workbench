# Evidence for review

Write the engineering decision first. For each conclusion, record the
property, scenario, scope, relevant bindings, source revision or digest,
engine version, effective limits, and the observed verdict. Keep the
model, command and evidence together so another engineer can reproduce
the result.

For a failure, describe the first relevant decision and the sequence
that shows its effect. For progress, record the event that establishes
the obligation and the portion of the execution that repeats without
discharging it. Name the scheduling assumptions that make the loop
admissible. Flag the cases where a different rule excludes the loop
while some unrelated failure remains.

Check that the design document accounts for each relevant policy
switch, verified violation, excluded outcome, and incomplete check.
Recheck related evidence when source, assumptions, scope, selected
configuration, or implementation observations change. A change to
linked implementation code is a reason to review the mapping and
rerun applicable tests. A file change alone does not establish
nonconformance.

When comparing a model with an implementation, collect observations
independently of the expected model result. Keep the recording and its
mapping identified. Report what was observed, which modeled paths were
compatible, where the first discrepancy was established, and which
application outcomes the mapping cannot distinguish. A matching finite
recording covers that run and the supplied observations.
