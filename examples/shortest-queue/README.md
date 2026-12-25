# Why is the shortest queue the wrong one?

A shop has two tills, and one of them is broken. It turns every shopper away at once, so nobody waits there. Its queue is the shortest in the shop. A shopper who joins the shortest queue is turned away, looks around, and joins the same queue again.

```sh
model-workbench check shortest_queue.model --all --trace-dir witnesses
```

| Rule | What to look for |
|---|---|
| ShortestQueue | `ShopperIsServed` fails. In the part of the witness that repeats, the shopper joins the broken till, is turned away, and chooses it again. |
| AnyTill | The shopper picks a till at random and is served in the end. `AtMostTwoRefusals` fails, because bad luck can repeat. |
| RopedForever | Two refusals in a row put a rope across a till. The shopper is never turned away more than twice. The rope also stays after the repair, so `RepairedTillReturns` fails. |
| RopeAndTest | A clerk tries a roped till now and then, and a sale takes the rope away. All three checks hold. |
| AllRoped | One cause breaks both tills, and both get a rope. The left till is repaired, but until the clerk tries it the shopper may not join any till. `SomeTillJoinable` fails, although `ShopperIsServed` still holds. |
| NeverRopeAll | If both tills have failed, the ropes don't count. If a till works, the shopper has a queue they can join. They can still be sent back to a till that already failed twice. |

`OnlyBrokenTillJoinable` shows the limit of that rule. The left till
can be repaired but still roped off. At that point, the
only queue the shopper can join leads to the broken right till.

Strong fairness models repeated choices. A till that the shopper can
join again and again is picked sooner or later. The scenarios with a clerk assume that the clerk keeps trying. Only **AllRoped** and **NeverRopeAll** assume that a broken till is repaired.

**Try a counterexample.** Replace `strong_fair(join(t))` with `weak_fair(join(t))`. **AnyTill** then fails. A shopper who has just been turned away can't join a till in that moment, so no till is open to them all the time. Weak fairness covers only a till that stays open.

## Where you meet this in software

A load balancer sends each request to the server with the fewest open requests. A server that fails fast finishes its requests quickly, looks idle, and attracts even more of them. The Amazon Builders' Library article [Implementing health checks](https://aws.amazon.com/builders-library/implementing-health-checks/) calls this a "black hole". It also describes load balancers that fail open, which means that they use all servers when every health check fails. **NeverRopeAll** uses the same idea with a count of refusals.

A rope is a circuit breaker or an ejected server. The clerk's test purchase is the probe that lets it return.

## What the model leaves out

The shop is busy by assumption: a working till always has a queue, and the model doesn't count its length. There is one shopper. A repaired till doesn't break again, and the limit of two refusals depends on that. The model says what can happen, and gives no probabilities. It also leaves out a shopper whose own card is refused everywhere, who could put a rope across a good till. A result of `holds` covers only this small case.
