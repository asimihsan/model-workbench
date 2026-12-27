# Can joining an open role lead to administrator access?

A service lets customers choose which roles people can join on their own.
A **setting** is a customer's list of open roles. It stays fixed during
one execution. An account's **state** is the set of roles it currently has.
Joining a role or promoting an account changes that state.

Here, customers can open Editor and Reviewer. Admin is always closed to
direct enrollment. A visitor starts as Guest. An approved employee
starts as Editor. Approval is a separate input that neither action can
change.

## Check the visitor and employee

From the repository root, build the CLI and run the declared queries.

```sh
cargo build --release -p model-workbench-cli
cli=target/release/model-workbench
model=examples/role-enrollment/role_enrollment.model
"$cli" check "$model" --all
```

Under the Editor-only rule, the checker can choose a legal setting
that opens Editor. The visitor joins Editor and then promotes to Admin.
Closing Admin to direct enrollment still allows promotion through that
two-action order.

The approval rule requires Editor and approval. The visitor invariant
holds across all four legal settings. Check the employee's reachability
query too. An approved employee can still become Admin in one action.
The policy that disables promotion also passes visitor safety. Its
employee query is unreachable and exposes the missing feature.

## Follow the same attempt under the approval rule

The contrast below fixes the customer setting to Editor open under both
rules. It checks the same attempted schedule under both policies.

```sh
traces=$(mktemp -d)
"$cli" contrast "$model" --mode behavior --property VisitorSafe \
  --baseline WeakEditorOpen --alternative ApprovedEditorOpen --trace-dir "$traces"
"$cli" replay "$model" "$traces/01-baseline.trace.json"
```

The join succeeds under both rules. The approval rule blocks the
promotion. The separate unpinned check supplies evidence across the
four legal settings, including settings where Editor is closed.

This model covers one account at a time, four roles, and an immutable
approval value. The regression checks all legal settings and compares
state counts, named-edge counts, and shortest witness lengths
with a finite reference. It also checks an alternate rule based on
Guest membership in a model where an account can remove that role.
