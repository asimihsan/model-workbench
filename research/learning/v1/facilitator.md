# Facilitator only · Design review practice v1

Share one participant card at a time. Keep this file and the observation
sheet separate. The participant can decline, pause or stop. Confirm
consent before timing, taking notes or retaining any response. Do not
record the screen, account details, clipboard or model text. Keep approved
notes outside the repository. Use only the public models.

## Before a session

1. Prepare standalone cards from a clean checkout with
   `mise run site:lesson-cards -- target/site/build.json target/cards`.
   Use a verified release manifest. The command pins every participant
   link to one full revision. Share only the generated card for the current
   step. The source cards contain placeholders. Record the full lesson
   commit and the deployed revision from
   [build.json](https://modelworkbench.dev/build.json). Confirm the pinned release
   includes the card commit and agrees with the workbench build manifest.
   Check the pinned
   URLs before inviting a participant. A local package can generate cards
   before it is available online. Never substitute an unversioned link.
2. Rehearse in a separate profile. Confirm the Getting started link,
   Rollback walkthrough, six Fencing checks and five verified replays.
   Use both direct worker links. Each must open the named worker with
   `ReservedCapacity`, `CompletionRequiresAdmission`, seven declared
   questions across all scenarios and no declared expectations. An older
   build may silently open Startup. Stop if the selected example is wrong.
3. Check the controls below. A diagnostic, cutoff or missing control
   invalidates the setup. Use a fresh profile for the participant.
4. Ask about prior experience with model checking, this tool, each model,
   earlier explanations and known solutions. Mark prior exposure per task.
   Count previously exposed contributors as pilot participants separately
   from the five first-time learners. Never treat repeat attempts or
   simulated learners as independent first attempts.

## Guided task

Give [start.md](start.md). Start the clock when Getting started loads.
Record first submission and first interpreted result separately. Stop
when the participant restores delivery and interprets the completion
example, or mark incomplete. Record detours, resets and help. Ask what
the last delivery did, what replay explains, which separate check covers
other executions, and what a cutoff would mean. Avoid coaching.

## Independent transfer

Reveal [decision.md](decision.md) only now. Alternate A-first and B-first
across participants. Start five minutes when both links become visible.
Record the first question, choices, outcomes and reasoning. Measure transfer without facilitator assistance in the ordinary product.

Record whether the learner saw or followed the built-in coverage prompt.
Keep its use separate from a spontaneous choice of check. A facilitator
hint, the tutorial hints or any outside help ends the independent attempt. Record the time and reason.
Keep unfinished attempts in the denominator. For assisted attempts, ask
when the rule applies, then which state would exercise it, then suggest
`FreshCompleted`. Record the earliest hint used.

The admission check holds over ten states on each worker. In
`ReservedCapacity`, A reaches `FreshCompleted` and B exhausts the search
without reaching it. Credit independent transfer only for establishing
both results and explaining why the invariant holds in both. Score a
progress counterexample separately. One infinite failure cannot rule
out a successful execution. Ask about that distinction after scoring.

## Optional handoff

Offer [handoff.md](handoff.md) after independent transfer. Score separately.
The lease grant alone does not establish storage protection. Check whether
the participant explains the acknowledged fence, what restart erases and
which observer remembers the obligation. A replay of a violation of the
stronger grant claim is not itself a stale-write violation.

## Debrief

Ask which control was hardest to find and what the participant would
change first. Record the page, the confusing action and one change to
retest. Keep pilot, first-time, assisted and simulated evidence separate.
Report counts for each criterion and their intersection. A successful
software preflight does not count as a learner observation.
