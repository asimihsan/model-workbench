------------------------- MODULE DecisionSchedule -------------------------
EXTENDS Integers, FiniteSets

CONSTANT
    \* @type: Int;
    DecisionVotes

VARIABLES
    \* @type: Int;
    step,
    \* @type: Int -> Int;
    estimates,
    \* @type: Int -> Int;
    endorsements,
    \* @type: Int -> Int;
    decisions,
    \* @type: Bool;
    repeated

Honest == 1..5
Senders == 1..6
Unknown == 2
Blank == [i \in Honest |-> Unknown]

Init ==
    /\ step = 0
    /\ estimates = [i \in Honest |-> IF i <= 2 THEN 1 ELSE 0]
    /\ endorsements = Blank
    /\ decisions = Blank
    /\ repeated = FALSE

\* One action per step. Response order in round two starts with B, A.
First == step < 15
Slot == step % 15
Actor == IF step = 25 THEN 2 ELSE IF step = 26 THEN 1 ELSE (step % 5) + 1

\* F sends zero proposals. Only A and B see them in the first phase.
ProposalView == IF First /\ Actor <= 2 THEN Senders \ {3 - Actor} ELSE Honest
Support(v) ==
    Cardinality({i \in ProposalView : (IF i = 6 THEN 0 ELSE estimates[i]) = v})
Endorse == IF Support(0) >= 4 THEN 0 ELSE IF Support(1) >= 4 THEN 1 ELSE Unknown

\* In the first response phase F tells A zero and everyone else unknown.
ResponseView == IF First THEN Senders \ {IF Actor = 1 THEN 5 ELSE 1} ELSE Honest
Reply(i) == IF i = 6 THEN (IF Actor = 1 THEN 0 ELSE Unknown) ELSE endorsements[i]
Votes(v) == Cardinality({i \in ResponseView : Reply(i) = v})
Allowed(v) ==
    IF Votes(0) >= DecisionVotes \/ Votes(1) >= DecisionVotes
    THEN Votes(v) >= DecisionVotes
    ELSE IF Votes(0) >= 2 \/ Votes(1) >= 2 THEN Votes(v) >= 2 ELSE TRUE

Respond(v) ==
    /\ Allowed(v)
    /\ estimates' = [estimates EXCEPT ![Actor] = v]
    /\ endorsements' = IF step = 14 THEN Blank ELSE endorsements
    /\ decisions' = IF Votes(v) >= DecisionVotes
                     THEN [decisions EXCEPT ![Actor] = v] ELSE decisions
    /\ repeated' = (repeated \/ (Votes(v) >= DecisionVotes /\ decisions[Actor] = v))

Next ==
    /\ step < 30
    /\ step' = step + 1
    /\ IF Slot < 5 THEN UNCHANGED <<estimates, endorsements, decisions, repeated>>
       ELSE IF Slot < 10 THEN
           /\ endorsements' = [endorsements EXCEPT ![Actor] = Endorse]
           /\ UNCHANGED <<estimates, decisions, repeated>>
       ELSE \E v \in {0, 1} : Respond(v)

Agreement == \A i, j \in Honest :
    decisions[i] = Unknown \/ decisions[j] = Unknown \/ decisions[i] = decisions[j]
NobodyDecides == \A i \in Honest : decisions[i] = Unknown
=============================================================================
