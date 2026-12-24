// Executable reference for the singleton Device scope in rollback.model.
module rollback {
  type Device = | Bus
  type MessageId = Upgrade | RollbackCommand
  type Release = V1 | V2
  type DeliveryOrder = Fifo | Reorderable
  type Message = { to: Device, release: Release }

  pure val Devices: Set[Device] = Set(Bus)
  pure val MessageIds: Set[MessageId] = Set(Upgrade, RollbackCommand)
  pure def payload(id: MessageId): Message = {
    to: Bus,
    release: if (id == Upgrade) V2 else V1,
  }

  var published: Set[MessageId]
  var pending: List[MessageId]
  var intent: Device -> Release
  var running: Device -> Release

  action init = all {
    published' = Set(),
    pending' = List(),
    intent' = Devices.mapBy(_ => V1),
    running' = Devices.mapBy(_ => V1),
  }

  action publish(id: MessageId): bool = all {
    not(id.in(published)),
    id == Upgrade or Upgrade.in(published),
    pending.length() < 2,
    published' = published.union(Set(id)),
    pending' = pending.append(id),
    intent' = intent.set(payload(id).to, payload(id).release),
    running' = running,
  }

  pure def deliverable(queue: List[MessageId], id: MessageId, order: DeliveryOrder): bool =
    if (queue.length() == 0) false
    else if (order == Fifo) queue.head() == id
    else queue.foldl(false, (found, queued) => found or queued == id)

  action deliver(id: MessageId, order: DeliveryOrder): bool = all {
    deliverable(pending, id, order),
    // Published IDs are unique, so filtering removes the same one as removeFirst.
    pending' = pending.select(queued => queued != id),
    running' = running.set(payload(id).to, payload(id).release),
    published' = published,
    intent' = intent,
  }

  action stutter = all {
    published' = published,
    pending' = pending,
    intent' = intent,
    running' = running,
  }

  action stepWithOrder(order: DeliveryOrder): bool = {
    nondet id = MessageIds.oneOf()
    any {
      publish(id),
      deliver(id, order),
      stutter,
    }
  }

  action stepFifo = stepWithOrder(Fifo)
  action stepReorderable = stepWithOrder(Reorderable)

  val Quiescent = published == MessageIds and pending.length() == 0
  val ConvergedWhenQuiescent = Quiescent implies running == intent

  // A counterexample to this invariant is a reachability witness for Quiescent.
  val NeverQuiescent = not(Quiescent)
}
