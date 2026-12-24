# Can a print shop lose an order without skipping a page?

A clerk writes a poster order on page one and a map order on page two. Each order rings a bell. The printer can hear a bell late, miss it, or lose both pending bells in a power cut. The ledger and bookmark survive.

Try the model with a build of Model Workbench that supports payload enums and scenario inheritance.

```sh
model-workbench check print_shop.model --all --trace-dir witnesses
```

Follow the bookmark in each witness. A page behind it will never be read again.

| Policy | What to look for |
|---|---|
| LateBookmark | The clerk takes an order during warmup. The printer starts at the end of the book and treats the order as complete. |
| BellsOnly | The printer saves its place at opening but hears the second bell first. Printing only the map moves the bookmark past the poster. |
| ReadThrough | Each bell prompts a scan of every unread page. The bookmark is safe. If the final bell is lost, an order can wait forever. |
| RoutineInspection | The printer also checks the ledger independently. A missed bell can delay an order, but every accepted order eventually prints under the stated fairness assumptions. |

**Try a counterexample.** Remove the fairness assumption for inspection. A scheduler can then postpone inspection forever even when the ledger contains an unread order. The progress check should fail while the bookmark invariant still holds.

The model covers one printer, at most two orders in a fixed sequence, and at most one outage. Printing and moving the bookmark are atomic. A continuously enabled warmup, bell handler or scheduled inspection eventually runs when its scenario specifies weak fairness. No assumption requires an order to be placed. The recovery query asks for an unprinted order whose pending bell is lost in the outage. The witness must show the printer warming up again and then printing that order during ledger inspection.
