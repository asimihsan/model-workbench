--------------------------- MODULE ReplicaRounds ---------------------------
EXTENDS Integers, FiniteSets

CONSTANTS
    \* @type: Int;
    Rounds,
    \* @type: Int;
    FreeCount,
    \* @type: Int;
    DecisionVotes

VARIABLES
    \* @type: Int -> Int;
    first,
    \* @type: Int -> Int;
    secondVotes,
    \* @type: Int -> Int;
    second,
    \* @type: Int -> Int;
    thirdVotes,
    \* @type: Int -> Int;
    third,
    \* @type: Int -> Int;
    decision

Correct == 1..5
Values == {0, 1}
Uncertain == 2
Pending == 3
Empty == [p \in Correct |-> Pending]

Init ==
    /\ first = Empty
    /\ secondVotes = Empty
    /\ second = Empty
    /\ thirdVotes = Empty
    /\ third = Empty
    /\ decision = Empty

\* Free replicas can finish a stage out of order. The first ordered replica
\* can also finish without waiting for members of the free prefix.
\* @type: (Int, Int -> Int) => Bool;
Ready(p, progress) ==
    /\ progress[p] = Pending
    /\ IF p <= FreeCount + 1 THEN TRUE ELSE progress[p - 1] # Pending

FinishFirst(p, v) ==
    /\ Ready(p, first)
    /\ (p = 1 => v = 0)
    /\ first' = [first EXCEPT ![p] = v]
    /\ decision' = IF p = 1 /\ DecisionVotes = 3
                   THEN [decision EXCEPT ![p] = 0]
                   ELSE decision
    /\ UNCHANGED <<secondVotes, second, thirdVotes, third>>

\* A hears all correct senders. Other replicas hear four correct senders
\* and the faulty sender, whose value differs across the two later rounds.
CorrectSenders(p) == IF p = 1 THEN Correct ELSE Correct \ {1}
\* @type: (Int, Int -> Int) => Bool;
ReadyInbox(p, proposals) ==
    \A q \in CorrectSenders(p): proposals[q] # Pending

\* @type: (Int, Int -> Int, Int, Int) => Int;
Support(p, proposals, faulty, v) ==
    Cardinality({q \in CorrectSenders(p) : proposals[q] = v}) +
    (IF p # 1 /\ faulty = v THEN 1 ELSE 0)

\* @type: (Int, Int -> Int, Int) => Int;
Endorsement(p, proposals, faulty) ==
    IF Support(p, proposals, faulty, 0) >= 4 THEN 0
    ELSE IF Support(p, proposals, faulty, 1) >= 4 THEN 1 ELSE Uncertain

EndorseSecond(p) ==
    /\ Rounds >= 2
    /\ Ready(p, secondVotes) /\ ReadyInbox(p, first)
    /\ secondVotes' = [secondVotes EXCEPT ![p] = Endorsement(p, first, 0)]
    /\ UNCHANGED <<first, second, thirdVotes, third, decision>>

EndorseThird(p) ==
    /\ Rounds = 3
    /\ Ready(p, thirdVotes) /\ ReadyInbox(p, second)
    /\ thirdVotes' = [thirdVotes EXCEPT ![p] = Endorsement(p, second, 1)]
    /\ UNCHANGED <<first, secondVotes, second, third, decision>>

\* @type: (Int -> Int, Int) => Int;
Votes(endorsements, v) == Cardinality({q \in Correct : endorsements[q] = v})
\* @type: (Int -> Int, Int) => Bool;
Allowed(endorsements, v) ==
    /\ \A q \in Correct: endorsements[q] # Pending
    /\ (Votes(endorsements, v) >= 2 \/
        (Votes(endorsements, 0) < 2 /\ Votes(endorsements, 1) < 2))

\* @type: (Int, Int, Int -> Int) => Bool;
Commit(p, v, endorsements) ==
    decision' = IF decision[p] = Pending /\ Votes(endorsements, v) >= DecisionVotes
                THEN [decision EXCEPT ![p] = v]
                ELSE decision

FinishSecond(p, v) ==
    /\ Rounds >= 2
    /\ Ready(p, second) /\ Allowed(secondVotes, v)
    /\ second' = [second EXCEPT ![p] = v]
    /\ Commit(p, v, secondVotes)
    /\ UNCHANGED <<first, secondVotes, thirdVotes, third>>

FinishThird(p, v) ==
    /\ Rounds = 3
    /\ Ready(p, third) /\ Allowed(thirdVotes, v)
    /\ third' = [third EXCEPT ![p] = v]
    /\ Commit(p, v, thirdVotes)
    /\ UNCHANGED <<first, secondVotes, second, thirdVotes>>

Next ==
    \E p \in Correct:
        \/ EndorseSecond(p)
        \/ EndorseThird(p)
        \/ \E v \in Values: FinishFirst(p, v) \/ FinishSecond(p, v) \/ FinishThird(p, v)

Agreement ==
    \A p, q \in Correct:
        decision[p] = Pending \/ decision[q] = Pending \/ decision[p] = decision[q]

=============================================================================
