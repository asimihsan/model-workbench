module fair_lock {
  type Client = Alice | Bob
  type Phase = Idle | Waiting | Critical

  pure val clients: Set[Client] = Set(Alice, Bob)
  var phase: Client -> Phase

  action init = phase' = clients.mapBy(c => Idle)

  val lockFree = clients.forall(c => phase.get(c) != Critical)
  val bothWaiting = clients.forall(c => phase.get(c) == Waiting)
  val notBothWaiting = not(bothWaiting)

  action request(c: Client): bool = all {
    phase.get(c) == Idle,
    phase' = phase.set(c, Waiting),
  }

  action acquire(c: Client): bool = all {
    phase.get(c) == Waiting,
    lockFree,
    phase' = phase.set(c, Critical),
  }

  action release(c: Client): bool = all {
    phase.get(c) == Critical,
    phase' = phase.set(c, Idle),
  }

  action move = {
    nondet c = clients.oneOf()
    any { request(c), acquire(c), release(c) }
  }

  action step = any { move, phase' = phase }

  val mutualExclusion = clients.filter(c => phase.get(c) == Critical).size() <= 1

  temporal noStarvation = clients.forall(c =>
    always((phase.get(c) == Waiting).implies(eventually(phase.get(c) == Critical)))
  )

  temporal weakReleases = clients.forall(c => release(c).weakFair(phase))
  temporal weakAcquires = clients.forall(c => acquire(c).weakFair(phase))
  temporal strongAcquires = clients.forall(c => acquire(c).strongFair(phase))

  temporal noStarvationWeak = (weakReleases and weakAcquires).implies(noStarvation)
  temporal noStarvationStrong = (weakReleases and strongAcquires).implies(noStarvation)
}
