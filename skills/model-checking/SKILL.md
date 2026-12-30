---
name: model-checking
description: Use Model Workbench to model finite software designs, investigate counterexamples, compare policies, and review the strength of verification evidence. Apply when the question depends on possible states, event order, faults, or progress.
---

# Model checking with Workbench

Start with the decision the investigation must inform. Model the smallest
scope that can represent the suspected interaction. Use a test or direct
inspection when the question depends on actual implementation behavior that
you have not mapped to the model.

1. Write the guarantee in plain language. Identify the affected entity,
   the event that establishes the obligation, the required result, and which
   assumptions make the promise reasonable.
2. Inventory how each external step can end. Distinguish a missing input,
   an unusable input, a transient failure, a partial effect, and a successful
   effect with a lost acknowledgement. Include outcomes supported by the
   design and mark unmodeled outcomes as assumptions.
3. Check the guarantee and exercise the situation that makes it relevant.
   Change the design in a way that should violate the guarantee. If the
   check still holds, inspect what the model permits and what the property
   actually asks. For multiple identities, verify that the important
   events concern the same identity in the same execution.
4. Replay a verified failure against the exact source and selection. When
   assessing a repair, test the saved execution and check the repair
   independently. Inspect reachability or progress so an overrestrictive
   repair cannot look sufficient just because it disabled the operation.
5. Report the version, finite scope, assumptions, checked result, evidence,
   and any unresolved questions. When computation ends at a cutoff, retain
   separately verified positive evidence and leave incomplete claims open.

Read [Modeling outcomes](references/outcomes.md) when designing actions or
modifying assumptions. Read [Checking the claim](references/verification.md)
when running checks or comparing repairs. Read [Evidence for review](references/review.md)
when reporting or reusing an investigation.
