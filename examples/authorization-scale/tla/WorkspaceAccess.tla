--------------------------- MODULE WorkspaceAccess ---------------------------
EXTENDS Integers, Sequences

CONSTANTS
    \* @type: Int;
    UserCount,
    \* @type: Int;
    WorkspaceCount,
    \* @type: Int;
    HomeWorkspaceCount,
    \* @type: Int;
    ChannelCount,
    \* @type: Int;
    RoleCount,
    \* @type: Str;
    AccessPolicy,
    \* @type: Bool;
    SelfGrant,
    \* @type: Bool;
    TrustRevoked,
    \* @type: Bool;
    OrdinaryGrant,
    \* @type: Bool;
    DelegatePromotion,
    \* @type: Bool;
    ReviewPromotion

VARIABLES
    \* @type: Seq(<<Int, Int, Str>>);
    invitations,
    \* @type: Seq(Seq(Int));
    grants,
    \* @type: Seq(Int);
    delegated,
    \* @type: Seq(Int);
    reviewed

vars == <<invitations, grants, delegated, reviewed>>

Guests == 1..(UserCount - 1)
Workspaces == 0..(WorkspaceCount - 1)
Channels == 0..(ChannelCount - 1)
Roles == 0..(RoleCount - 1)
Viewer == 0
Administrator == 1
Home(channel) == channel % HomeWorkspaceCount

Init ==
    /\ invitations = <<>>
    /\ grants = <<>>
    /\ delegated = <<>>
    /\ reviewed = <<>>

 \* @type: (Seq(a), a) => Bool;
Contains(sequence, item) ==
    \E index \in DOMAIN sequence: sequence[index] = item

PhaseAt(user, workspace, phase) ==
    Contains(invitations, <<user, workspace, phase>>)

Active(user, workspace) ==
    PhaseAt(user, workspace, "member") \/ PhaseAt(user, workspace, "acceptedRevoked")

MatchesWorkspace(user, channel) ==
    IF AccessPolicy = "any"
    THEN \E workspace \in Workspaces: Active(user, workspace)
    ELSE Active(user, Home(channel))

Access(user, channel) ==
    /\ \E role \in Roles: Contains(grants, <<user, channel, role>>)
    /\ AccessPolicy = "stored" \/ MatchesWorkspace(user, channel)

Issue(user, workspace) ==
    /\ Len(invitations) < 2
    /\ \A index \in DOMAIN invitations:
        LET ticket == invitations[index]
        IN ~(ticket[1] = user /\ ticket[2] = workspace)
    /\ invitations' = Append(invitations, <<user, workspace, "pending">>)
    /\ UNCHANGED <<grants, delegated, reviewed>>

ChangePhase(user, workspace, before, after) ==
    \E index \in DOMAIN invitations:
        /\ invitations[index] = <<user, workspace, before>>
        /\ invitations' = Append(
            SubSeq(invitations, 1, index - 1) \o SubSeq(invitations, index + 1, Len(invitations)),
            <<user, workspace, after>>)
        /\ UNCHANGED <<grants, delegated, reviewed>>

AddGrant(user, channel, role) ==
    LET
        \* @type: Seq(Int);
        grant == <<user, channel, role>>
    IN /\ Len(grants) < 2
       /\ ~Contains(grants, grant)
       /\ grants' = Append(grants, grant)
       /\ UNCHANGED <<invitations, delegated, reviewed>>

GrantOrdinary(user, channel) ==
    /\ OrdinaryGrant
    /\ MatchesWorkspace(user, channel)
    /\ \E role \in Roles \ {Administrator}: AddGrant(user, channel, role)

SelfElevate(user, channel) ==
    SelfGrant /\ AddGrant(user, channel, Administrator)

Delegate(user, channel) ==
    /\ Active(user, Home(channel))
    /\ delegated = <<>>
    /\ delegated' = <<user, channel>>
    /\ UNCHANGED <<invitations, grants, reviewed>>

Review(user, channel) ==
    /\ Active(user, Home(channel))
    /\ reviewed = <<>>
    /\ reviewed' = <<user, channel>>
    /\ UNCHANGED <<invitations, grants, delegated>>

Promote(user, channel) ==
    /\ Active(user, Home(channel))
    /\ DelegatePromotion /\ ReviewPromotion
    /\ delegated = <<user, channel>> /\ reviewed = <<user, channel>>
    /\ AddGrant(user, channel, Administrator)

Next ==
    \E user \in Guests:
        \/ \E workspace \in Workspaces:
            \/ Issue(user, workspace)
            \/ ChangePhase(user, workspace, "pending", "revoked")
            \/ ChangePhase(user, workspace, "pending", "member")
            \/ TrustRevoked /\ ChangePhase(user, workspace, "revoked", "acceptedRevoked")
            \/ ChangePhase(user, workspace, "member", "removed")
        \/ \E channel \in Channels:
            \/ GrantOrdinary(user, channel)
            \/ SelfElevate(user, channel)
            \/ Delegate(user, channel)
            \/ Review(user, channel)
            \/ Promote(user, channel)

NoUnexpectedAdmin ==
    \A user \in Guests, channel \in Channels: ~Contains(grants, <<user, channel, Administrator>>)

NoRevokedAcceptance ==
    \A user \in Guests, workspace \in Workspaces: ~PhaseAt(user, workspace, "acceptedRevoked")

AccessIsLocal ==
    \A user \in Guests, channel \in Channels: Access(user, channel) => Active(user, Home(channel))

AuthorizationSafe == NoUnexpectedAdmin /\ NoRevokedAcceptance /\ AccessIsLocal

IntendedGrant ==
    /\ Active(1, Home(0))
    /\ Contains(grants, <<1, 0, Viewer>>)
    /\ Access(1, 0)

StaleViewerAfterRemoval ==
    /\ PhaseAt(1, Home(0), "removed")
    /\ Contains(grants, <<1, 0, Viewer>>)
    /\ Access(1, 0)

NoIntendedGrant == ~IntendedGrant
NoStaleViewerAfterRemoval == ~StaleViewerAfterRemoval
=============================================================================
