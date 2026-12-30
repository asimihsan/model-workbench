# Modeling outcomes

An operation that consumes an input may need distinct actions or branches
for accepting it, rejecting it, losing it, and leaving it pending. Use
separate outcomes when the next legal behavior depends on which happened.
Include all outcomes relevant to the decision, and explain why others
fall outside the scope.

| Operation | Outcome to consider | What should be visible in the model |
| --- | --- | --- |
| Obtain a credential | No credential arrives | A pending obligation without a usable credential |
| Use a credential | It arrives but is permanently invalid | The attempt happened and the obligation still remains |
| Use a credential | The provider fails temporarily | A retry may succeed if the provider recovers |
| Apply a request | The effect commits and its reply is lost | A retry can observe the prior effect or repeat it |
| Apply two updates | A crash separates the writes | Recovery can inspect different durable facts |
| Receive a delayed event | It refers to an earlier generation | Its identity remains distinct from a current event |
| Remove a capability | Local and remote state diverge briefly | A stale replica can still see the older permission |

If `Use` can only succeed, weak fairness can force a successful effect
when the action remains continuously enabled. Ask which step the
implementation can actually guarantee will happen. An attempt can
be scheduled even when its effect repeatedly fails. Decide what
makes failure transient or permanent and express that separately from
scheduling fairness.

Look for defects that require two effects to fail together. A state flag
and a durable receipt may each let an agent proceed. Suppressing just
one can leave the other sufficient. Check the combination while keeping
unrelated effects, such as consumption or acknowledgement, if those
effects remain possible in the implementation.

A queue requires ordering; a set can express only membership. A bound of
one element cannot expose a defect that needs two concurrent items. Use
the smallest bound that captures the interaction, then increase one
dimension at a time. Record deliberate omissions in the investigation.

Use a scenario binding to vary one policy or environment setting at a
time. Check that the model admits a starting configuration under those
bindings. Workbench reports no admissible instance when the facts
contradict one another. An empty quantified domain can satisfy a
guarantee without exercising it. Use sufficient
scope to include both the affected entity and a plausible distractor,
such as a new connection alongside the stale one.
