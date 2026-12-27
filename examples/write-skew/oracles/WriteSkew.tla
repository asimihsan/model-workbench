------------------------------- MODULE WriteSkew -------------------------------
\* Original two-transaction illustration of snapshot write skew.

CONSTANT
    \* @type: Bool;
    ValidateRead

VARIABLES
    \* @type: Str -> Bool;
    online,
    \* @type: Str -> Str;
    phase,
    \* @type: Str -> Bool;
    sawOnline

Workers == {"Ada", "Ben"}

OtherOnline(w) == \A other \in Workers \ {w} : online[other]

Init ==
    /\ online = [w \in Workers |-> TRUE]
    /\ phase = [w \in Workers |-> "Idle"]
    /\ sawOnline = [w \in Workers |-> FALSE]

MayCommit(w) == sawOnline[w] /\ (~ValidateRead \/ OtherOnline(w))

Begin(w) ==
    /\ phase[w] = "Idle"
    /\ phase' = [phase EXCEPT ![w] = "Reading"]
    /\ sawOnline' = [sawOnline EXCEPT ![w] = OtherOnline(w)]
    /\ UNCHANGED online

Commit(w) ==
    /\ phase[w] = "Reading"
    /\ MayCommit(w)
    /\ phase' = [phase EXCEPT ![w] = "Committed"]
    /\ online' = [online EXCEPT ![w] = FALSE]
    /\ UNCHANGED sawOnline

Abort(w) ==
    /\ phase[w] = "Reading"
    /\ ~MayCommit(w)
    /\ phase' = [phase EXCEPT ![w] = "Aborted"]
    /\ UNCHANGED <<online, sawOnline>>

Next == \E w \in Workers : Begin(w) \/ Commit(w) \/ Abort(w)

Spec == Init /\ [][Next]_<<online, phase, sawOnline>>

SomeOnline == \E w \in Workers : online[w]
HasCommit == \E w \in Workers : phase[w] = "Committed"
HasAbort == \E w \in Workers : phase[w] = "Aborted"
BothReading == \A w \in Workers : phase[w] = "Reading"

================================================================================
