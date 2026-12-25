# Is "somebody is in room 4" enough?

Dr Reed works in room 4. The clinic moves Dr Reed to room 7, and Dr Hill takes over room 4. The front desk still has the old room number on Dr Reed's card.

Before it sends a patient, the desk rings the room on the card and asks whether anybody is there. Somebody is, so Dr Reed's patient walks to room 4 and sees Dr Hill.

```sh
model-workbench check room_four.model --all --trace-dir witnesses
```

| Rule | What to look for |
|---|---|
| IsAnybodyThere | Dr Hill answers the call, and the desk sends Dr Reed's patient in. `NeverTheWrongDoctor` fails. |
| IsDrReedThere | The desk asks for the name. The check holds, as long as nobody moves while the patient walks. |
| MoveDuringWalk | The desk asks for the name, and Dr Reed answers. Then Dr Reed moves out and Dr Hill moves in before the patient arrives. The answer was right when the desk heard it. |
| NameAtTheDoor | The doctor also asks at the door who the patient has come to see, and sends back a patient for somebody else. The check holds, and the patient can reach Dr Reed in room 7 after Dr Hill sends them back. |

`SeenAfterHillRefuses` looks for that recovery. An empty room also
sends the patient back, but only a refusal by Dr Hill counts. The same
witness is unreachable in **MoveDuringWalk**, which has no door check.

**Try another question.** If the door decides, what does the desk's question buy? Add these lines before the model's last brace. They take the question away and look for a wasted walk:

```text
predicate WastedWalk =
  patient == WalkingTo(Room4) and inside[Room4] == Works(Hill)
scenario DoorOnly extends NameAtTheDoor {
  bind movesDuringWalk = false
  bind deskNamesDoctor = false
}
find reachable WastedWalk in DoorOnly expect found
```

Then remove the line `bind deskNamesDoctor = false`. The walk is now `unreachable`, because the desk hears first who is in the room.

## Where you meet this in software

When a server stops, its address can go to a different service while a load balancer or a client still uses it for the old one. If the health check only asks "are you well?", the new service says yes, and requests go to the wrong place.

There are two places to put the name:

- **In the health check.** The [gRPC health checking protocol](https://github.com/grpc/grpc/blob/master/doc/health-checking.md) has a field for the service name, and a server answers `NOT_FOUND` for a name that it hasn't registered. A check with an empty name asks only about the server as a whole.
- **In each request.** In HTTP, a server can refuse a request that was meant for another server with [status 421, Misdirected Request](https://www.rfc-editor.org/rfc/rfc9110.html#section-15.5.20).

The health check saves wasted trips. The name in the request still protects when the address changes hands after the check.

## What the model leaves out

There are two rooms, two doctors and one patient. The desk rings and sends the patient in one step. Nobody has to correct the card, so the model doesn't check that the patient is seen in the end. A result of `holds` covers only this small case.
