# How large an authorization model can we check?

A workspace owner grants members access to channels. A revoked invitation
should stay revoked, and removing a member should end their access. A
policy that denies every grant satisfies the safety checks and fails the
legal-grant reachability check.

Generate a scope, then screen it with the Workbench browser engine.

```sh
python3 examples/authorization-scale/generate.py small > /tmp/authorization-small.model
node examples/authorization-scale/screen.cjs "$BUNDLE_DIR/engine.js" /tmp/authorization-small.model 5000000
```

Each scenario fixes its configuration. The two-entry invitation and
grant stores retain insertion order. Use a case such as `users-3` to grow
one dimension from Tiny. The independent workspace sweep keeps two
channels, so extra workspaces can issue invitations and have no home
channel. A cutoff leaves the expected verdict unverified.
