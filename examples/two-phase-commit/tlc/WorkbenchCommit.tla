---- MODULE WorkbenchCommit ----
EXTENDS TwoPhase

Consistent == TC!TCConsistent
BeforeAllCommitted == ~ (\A manager \in RM : rmState[manager] = "committed")

Timeout(manager) ==
    /\ rmState[manager] = "prepared"
    /\ rmState' = [rmState EXCEPT ![manager] = "aborted"]
    /\ UNCHANGED <<tmState, tmPrepared, msgs>>

BrokenNext == TPNext \/ \E manager \in RM : Timeout(manager)
BrokenSpec == TPInit /\ [][BrokenNext]_<<rmState, tmState, tmPrepared, msgs>>
====
