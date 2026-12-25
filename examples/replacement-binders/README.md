# Which replacement binder is current?

Head office sends complete binders of rules to a branch, and each new binder replaces the one on the shelf. Every binder has a random label. The branch can tell that two labels differ. It can't tell which binder is older.

The branch hires a courier. If that courier seems lost, the branch hires a second one, who starts by telling the office which label is on the shelf. The first courier may still turn up later.

```sh
model-workbench check replacement_binders.model --all --trace-dir witnesses
```

| Rule | What to look for |
|---|---|
| AnyCourier | The second courier brings the summer binder. Then the first courier turns up with the spring binder, and the branch puts it on the shelf. `NoOlderBinder` fails. |
| NewestCourier | The branch switches as soon as it hires the second courier. The office switches when it reads that courier’s first receipt. Each courier makes one trip at a time. Every check holds, also after a backup. |
| LateReceiptCounts | The branch follows the rule and the office doesn't. After a flood, the branch goes back to an old copy of its shelf and says so through a new courier. Then the first courier's receipt for the spring binder arrives. The office believes it, sends nothing more, and the branch waits forever. |
| SilentBackup | The branch goes back to an old copy of its shelf and tells nobody. The office still has the receipt for the spring binder and sees nothing to do. `SettledIsCurrent` fails. |

The branch uses the hiring order and compares binder labels for
equality. After a backup, the second courier starts by reporting what
is on the shelf. Once the office reads that report, it ignores later
receipts from the first courier.

`BranchCatchesUp` assumes weak fairness for sending and for both ends of a trip, so a courier arrives in the end. Nothing limits how late.

**Try a change.** Bind `canRestoreBackup = false` in **LateReceiptCounts**. Both of its checks then hold. The office's half of the rule looks unnecessary until the day that somebody restores a backup.

## Where you meet this in software

A binder is a full snapshot, such as a configuration, which a server sends under a random version. The courier is a connection, and hiring a new one is a reconnect. The receipt is the client's acknowledgment. After a reconnect, the old connection can still deliver its last snapshot.

The [xDS protocol](https://www.envoyproxy.io/docs/envoy/latest/api-docs/xds_protocol), which sends configuration to proxies, works in a similar way. A nonce ties each acknowledgment to one stream, like the office's half of the rule. In state-of-the-world xDS, the first request on a new stream can name the last version that the client saw, like the second courier’s first report. HTTP entity tags have the same limit as the binders' labels: [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110.html#section-8.8.3) defines them as opaque values that tell representations apart.

[How to do distributed locking](https://martin.kleppmann.com/2016/02/08/how-to-do-distributed-locking.html) explains why a random value can't fence off a delayed writer, and why a number that always increases can. The [lease fencing example](../fencing/README.md) models that case. For the backup, the etcd documentation warns that [clients may see revisions go back after a restore](https://etcd.io/docs/v3.6/op-guide/recovery/) and offers a way to raise them.

## What the model leaves out

There are two editions, two couriers and at most one backup, which the branch restores before it hires the second courier. The model allows any older edition in the restored backup. It keeps no list of snapshots. No two editions share a label, and nobody changes a binder on the way. A result of `holds` covers only this small case.
