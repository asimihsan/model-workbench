# Workshop claims

Two workshop sessions share a reception desk. A paper claim identifies its
session and a single admission. The desk can start the afternoon session
while morning claims are still waiting in the queue.

- **SafeDesk** checks both the session and that the claim is waiting. Admission
  consumes the claim and records the visit in one step.
- **ReusableClaim** records the visit but leaves the claim waiting. The same
  claim can be presented again.
- **UncheckedSession** consumes each claim once but accepts a morning claim
  after the afternoon session starts.
- **ScheduledCleanup** keeps the safe admission rules and assumes weak fairness
  for each continuously enabled clearance. Stale claims eventually clear.
  Without that assumption, the desk can leave them in the queue indefinitely.

The model distinguishes admission safety from queue cleanup. It checks two
claim identities and one transition from morning to afternoon. The successes
show that both admissions and both clearances are possible.
