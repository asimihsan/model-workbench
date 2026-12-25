# Can a reader skip a form that is filed late?

Visitors to an office take a number at the door, fill in a form, and file it when it's complete. A clerk reads the filed forms and keeps a bookmark at the last number read. The numbers show who arrived first. They don't show whose form will be ready first.

Suppose number two is filed while number one is still being filled in. The clerk reads number two and moves the bookmark there. When number one is filed, it's already behind the bookmark, and nobody reads it.

```sh
model-workbench check numbered_tickets.model --all --trace-dir witnesses
```

| Rule | What to look for |
|---|---|
| HighestNumber | The clerk reads whatever is filed and moves on. `NoFormSkipped` fails when number one is filed behind the bookmark. |
| NumberAtDesk | The desk gives out a number and takes the form before it serves the next visitor. No form is skipped. The price is that `TwoWriting` is unreachable: while one visitor writes, everyone else waits for a number. |
| StopAtGap | The clerk stops at the first number that hasn't been filed. No form is skipped, but a visitor who takes a number and goes home blocks everyone behind it. `EveryFormRead` fails. |
| VoidLateTickets | The office can void a number that is still open, and the clerk then passes it. Both checks hold. From behind the desk, a slow visitor and an absent one look the same, so a slow visitor can lose the number. |
| VoidStillAccepted | The slow visitor files the void number, and the office accepts it. The bookmark has already passed that number, and `NoFormSkipped` fails again. |

`EveryFormRead` assumes weak fairness for filing and reading. An action
that stays enabled eventually runs. Leaving or voiding the ticket can
disable filing, even if a visitor was still writing. **VoidLateTickets**
also assumes that the office voids a number that stays open. A visitor
can go home and leave a gap that blocks the clerk in **StopAtGap**.

**Try a counterexample.** Remove the fairness assumption for `voidTicket`. The office may then put off the decision forever. `EveryFormRead` fails, and `NoFormSkipped` still holds.

[Print Shop](../print-shop/README.md) and [Photo Submission](../photo-submission/README.md) show two other ways for a bookmark to pass unread work.

## Where you meet this in software

A database sequence or an auto-increment column hands out a number when a transaction asks for it. Other readers see the row only after the commit, and a transaction with a later number can commit first. A job that asks for every row above the highest number it has seen can then miss a row for good.

The PostgreSQL documentation explains that [an aborted transaction leaves a gap in a sequence](https://www.postgresql.org/docs/current/functions-sequence.html), so a reader that stops at a gap needs a rule for numbers that will never arrive. It also says that [an exclusive lock on a counter table can provide numbers without gaps](https://www.postgresql.org/docs/current/sql-createsequence.html), at a much higher cost when many transactions need a number at once. **NumberAtDesk** pays that cost.

A job can void a number with a placeholder row under the same unique key, because the database refuses whichever row comes second. That doesn't help if the slow transaction has already inserted its row: [the job then waits until that transaction ends](https://www.postgresql.org/docs/current/index-unique-checks.html). Another way is to keep the bookmark by transaction ID, and to stop below [the lowest ID that is still active](https://www.postgresql.org/docs/current/functions-info.html#FUNCTIONS-INFO-SNAPSHOT).

## What the model leaves out

There are three numbers and one clerk. Reading a form and moving the bookmark are one step. A visitor with a void number doesn't come back for a new one, and the model has no clock to say how long is too long. A result of `holds` covers only this small case.
