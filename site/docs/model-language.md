# Model syntax

A source file contains one `model Name { ... }`. Declarations name
the values, actions and checks inside that block. Start with the
[worked examples](examples.md) or use this page to look up a form.
The [built-in reference](built-in-functions.md) documents the available
types, collection functions and their bounds.

## Declarations

| Grammar form | Example | Meaning |
| --- | --- | --- |
| `model` | `model AccessIndex { ... }` | Encloses the declarations. |
| `sig` | `sig Reader` | Declares an atom type whose finite scope comes from a scenario. |
| `enum` | `enum Room { Library, Archive }` | Declares a finite type. Payload variants such as `Ready(Notice)` carry typed values. |
| `record` | `record Ticket { room: Room }` | Defines named fields. Construct a value with `Ticket { room: Library }`. |
| `const` | `const threshold: Nat` | Keeps one value per configuration throughout a behavior. A free constant needs a finite domain. |
| `var` | `var open: Bool` | Gives the state a field. The field needs a finite type. |
| `fn` | `fn canReach(r: Reader): Bool = ...` | Evaluates a typed expression with local parameters. Arguments evaluate before the body. |
| `predicate` | `predicate Eligible = ...` | Names a Boolean expression for a query or another expression. Its reads must be legal where it is used. |
| `fact` | `fact OwnersAgree = ...` | Constrains static configurations. It reads constants and atom domains. |
| `init` | `init { not open }` | Selects initial states for each admissible configuration. Structural queries can run without it. |
| `action when` | `action set() when not open { open := true }` | Enables a named edge when its guard holds. Every assignment reads the source state, all writes take effect together, and unwritten variables carry forward. |
| `action where` | `action toggle() where { open' == not open }` | Admits every typed destination that satisfies the relation. Add a primed equality for each field you want to carry forward. |
| `invariant` | `invariant Safe = ...` | Claims a predicate holds in every reachable state, or over admissible configurations in a stateless model. |
| `action invariant` | `action invariant Alternates = open != open'` | Claims a predicate holds across every reachable named edge, including named self-loops. |
| `temporal` | `temporal Progress = always(open implies eventually(not open))` | Expresses an eventual response to a trigger. An outer `all` can ground the response for each value in a declared signature or enum. |
| `scenario` | `scenario Exact extends Base { ... }` | Names a model configuration. A child inherits its parent's scope, bindings and assumptions. |
| `scope` | `scope Reader = {ada}` or `scope Reader = exactly 1` | Supplies named atoms or a count for a signature. A child can replace a scope. |
| `bind` | `bind threshold = 2` | Pins a constant. A child can replace the value. A fixed `Nat` can be a policy parameter even though a free `Nat` has no enumerable domain. |
| `assume` | `assume weak_fair(toggle())` | Adds a named or unnamed scheduling assumption for temporal checks. Inherited assumptions accumulate. |
| `find instance` | `find instance ReachesRoom in Exact expect found` | Searches static configurations for a satisfying assignment. Use `expect found` or `expect not_found`. The CLI reports `instance-found` or `instance-not-found`. |
| `find reachable` | `find reachable Opened in Exact expect found` | Searches behaviors for a finite witness. Its verdicts are `found` and `unreachable`. |
| `check` | `check Alternates in Exact expect holds` | Checks a declared claim. Its verdicts are `holds` and `violation` when the check completes. |
| `expect` | `expect holds` | Compares the actual verdict with the author’s expectation. A cutoff leaves the comparison unresolved. |

An unprimed variable reads the current state. A primed variable reads
the destination and belongs in a relation or an action invariant.
Parameters, quantified names and pattern bindings have local scope.
An inner binding can shadow an outer one. A `match` needs one arm per
variant and evaluates the selected arm.

## Reserved words

Choose identifiers other than these grammar keywords.

`action`, `all`, `and`, `any`, `assume`, `bind`, `check`, `const`,
`else`, `enum`, `exactly`, `expect`, `extends`, `fact`, `false`,
`find`, `fn`, `if`, `implies`, `in`, `init`, `instance`, `invariant`,
`is`, `map`, `match`, `model`, `not`, `or`, `predicate`, `reachable`,
`record`, `scenario`, `scope`, `sig`, `temporal`, `then`, `true`,
`union`, `var`, `when`, and `where`.

## Operator precedence

The rows run from tightest to loosest binding. Parentheses make the
intended grouping explicit.

| Grammar level | Forms | Grouping |
| --- | --- | --- |
| `postfix` | `f(x)`, `tickets[r]`, `tickets[r].room`, `left.right` | Repeated postfix operations apply from left to right. A dot selects a record field or joins the last column of the left relation with the first column of the right. |
| `prefix` | `not p` | Repeated negations nest toward the operand. |
| `union` | `a union b` | Left associative. |
| `comparison` | `==`, `!=`, `<`, `in`, `is` | One comparison at this level. Use `and` to combine comparisons. `<` compares naturals. `is` tests an enum variant. |
| `conjunction` | `p and q` | Left associative. A false left operand skips the right operand. |
| `disjunction` | `p or q` | Left associative. A true left operand skips the right operand. |
| `implies` | `p implies q` | Right associative. A false antecedent skips the consequent. |

### Full expressions

| Grammar form | Example | Meaning |
| --- | --- | --- |
| `all` | `all x in S: condition` | True when every value satisfies the condition. An empty domain makes it true. |
| `any` | `any x in S: condition` | True when at least one value satisfies the condition. An empty domain makes it false. |
| `map` | `map x in Key: value` | Constructs a total map over a named finite key type. |
| `filter` | `{ x in S \| condition }` | Keeps matching values in a set. |
| `if` | `if condition then yes else no` | Evaluates the selected branch. |
| `match` | `match slot { Empty => false, Ready(n) => n == Older }` | Evaluates the selected variant's arm and binds its payload. |

Quantifiers and filters iterate a set or a named finite domain such as
`Bool`, a signature or an enum. A filter ends at its closing brace. An
unbraced quantifier body extends to the enclosing expression boundary. Parenthesize a full
expression when using it as an operator's operand.

Guard calls such as `head` with `length(q) != 0` when the sequence might
be empty. An evaluated invalid operation produces an evaluation
diagnostic. A work cutoff means the available analysis or search could
not finish.

## Read maps, records and joins

A reader has a ticket that names a room. A grant and a corridor
can give that reader a route to the ticket's room.
`r.grants.corridors` returns the destination rooms for reader `r`.
`tickets[r].room` reads a field from the ticket.

```text
model AccessIndex {
  sig Reader
  enum Room { Library, Archive }
  record Ticket { room: Room }
  const tickets: TotalMap<Reader, Ticket>
  const grants: Rel<Reader, Room>
  const corridors: Rel<Room, Room>
  const threshold: Nat
  var open: Bool

  fn canReach(r: Reader): Bool = tickets[r].room in r.grants.corridors
  fact KnownRoutes = all r in Reader: canReach(r)
  predicate ReachesRoom = (any r in Reader: canReach(r)) and threshold < 3
  predicate Opened = open

  init { not open }
  action toggle() where { open' == not open }

  invariant Precedence = true or false and false
  invariant RightAssociative = false implies true implies false
  action invariant Alternates = open != open'

  scenario Exact {
    scope Reader = {ada}
    bind tickets = {ada: Ticket { room: Archive }}
    bind grants = {(ada, Library)}
    bind corridors = {(Library, Archive)}
    bind threshold = 2
  }

  find instance ReachesRoom in Exact expect found
  find reachable Opened in Exact expect found
  check Precedence in Exact expect holds
  check RightAssociative in Exact expect holds
  check Alternates in Exact expect holds
}
```

Save the source as `access-index.model` and run
`model-workbench check access-index.model --all`.

## Preserve order through one delivery path

A notice service sends an older and a newer version. One FIFO queue
moves each notice to a buffer. A separate action handles the buffered
notice. The set of sent notices records membership. The sequence
records which notice can leave the queue first. A sequence such as
`[Older, Newer, Older]` also distinguishes repeated occurrences. A single variable
suffices to remember the version on display.

[Test a third queue slot](built-in-functions.md#retry-window)
to see how a duplicate can escape a check written for two slots.

The two-slot sequence bounds storage. `policyCap` sets a separate
admission policy. In a smaller scenario it allows only one waiting
notice, even though the sequence can hold two.

```text
model NoticeDelivery {
  enum Notice { Older, Newer }
  enum Slot { Empty, Ready(Notice) }
  const first: Notice
  const policyCap: Nat
  const deliveryEnabled: Bool
  const rejectStale: Bool

  var pending: Seq<Notice, 2>
  var sent: Set<Notice>
  var handled: Set<Notice>
  var buffered: Slot
  var displayed: Slot

  fn waiting(n: Notice): Bool = contains(pending, n)
  fn inBuffer(n: Notice): Bool = buffered == Ready(n)

  init {
    pending == [] and sent == {} and handled == {}
    and buffered == Empty and displayed == Empty
  }

  action send(n: Notice) when not (n in sent)
    and (n == first or first in sent)
    and length(pending) < policyCap and queueHasRoom(pending) {
    pending := append(pending, n)
    sent := sent union {n}
  }

  action receive(n: Notice) when deliveryEnabled and buffered == Empty
    and queueCanTake(pending, n, true) {
    pending := removeFirst(pending, n)
    buffered := Ready(n)
  }

  action show(n: Notice) when inBuffer(n) {
    buffered := Empty
    handled := handled union {n}
    displayed := if rejectStale and displayed == Ready(Newer)
      then Ready(Newer) else Ready(n)
  }

  invariant Conserved = all n in Notice:
    ((n in sent) == (waiting(n) or inBuffer(n) or n in handled))
    and (waiting(n) implies not inBuffer(n) and not (n in handled))
    and (inBuffer(n) implies not (n in handled))

  action invariant NeverShowOlder =
    displayed == Ready(Newer) implies displayed' == Ready(Newer)

  temporal EventuallyHandled = all n in Notice:
    always(n in sent implies eventually(n in handled))

  predicate Handled = handled != {}
  predicate BothHandled = Older in handled and Newer in handled
    and displayed == Ready(Newer)
  predicate BufferedBeforeDisplay = buffered != Empty and displayed == Empty
  predicate TwoWaiting = length(pending) == 2

  scenario Ordered {
    bind first = Older
    bind deliveryEnabled = true
    bind rejectStale = false
    bind policyCap = 2
  }
  scenario Reversed extends Ordered { bind first = Newer }
  scenario Guarded extends Reversed { bind rejectStale = true }
  scenario Disabled extends Ordered { bind deliveryEnabled = false }
  scenario OneWaiting extends Ordered { bind policyCap = 1 }
  scenario Scheduled extends Ordered {
    assume all n in Notice: weak_fair(receive(n))
    assume all n in Notice: weak_fair(show(n))
  }

  check Conserved in Ordered expect holds
  check Conserved in Reversed expect holds
  check Conserved in Guarded expect holds
  check Conserved in Disabled expect holds
  check Conserved in OneWaiting expect holds
  check NeverShowOlder in Ordered expect holds
  check NeverShowOlder in Reversed expect violation
  check NeverShowOlder in Guarded expect holds
  check NeverShowOlder in Disabled expect holds
  find reachable Handled in Ordered expect found
  find reachable BothHandled in Guarded expect found
  find reachable Handled in Disabled expect unreachable
  find reachable BufferedBeforeDisplay in Ordered expect found
  find reachable TwoWaiting in Ordered expect found
  find reachable TwoWaiting in OneWaiting expect unreachable
  check EventuallyHandled in Ordered expect violation
  check EventuallyHandled in Scheduled expect holds
  check EventuallyHandled in Disabled expect violation
}
```

Save the source as `notice-delivery.model`.

For the commands below, [use the CLI from your checkout](getting-started.md#session-cli).

```sh
model-workbench check notice-delivery.model --all
model-workbench check notice-delivery.model --scenario Reversed \
  --property NeverShowOlder --trace reversed.json
model-workbench replay notice-delivery.model reversed.json
```

In `Reversed`, FIFO faithfully delivers the newer notice first.
The subsequent display of the older notice breaks `NeverShowOlder`.
The `BothHandled` probe shows that `Guarded` can handle both versions
on one path and keep the newer version on display.

The `Disabled` scenario satisfies the display-order invariant because
nothing reaches the display. The `Handled` probe exposes that gap.
`BufferedBeforeDisplay` checks that the model can stop between receiving
a notice and showing it. Conservation, display order and eventual
handling make separate claims. The eventual-handling check needs a
scheduling assumption even when the other two checks hold.
