module packages

abstract sig Name {}
one sig App, Lib extends Name {}
abstract sig Version {}
one sig V1, V2 extends Version {}

sig Package {
  name: one Name,
  version: one Version,
  requires: set Package
}

one sig Resolver { var installed: set Package }

fact Catalog {
  all disj p, q: Package | p.name != q.name or p.version != q.version
  no p: Package | p in p.^requires
  all p: Package | all disj a, b: p.*requires | a.name != b.name
}

fact Init { no Resolver.installed }

fun candidate[p: Package]: set Package {
  let closure = p.*requires |
    closure + { q: Resolver.installed | q.name not in closure.name }
}

pred complete[ps: set Package] {
  all p: ps | p.^requires in ps
}

pred install[p: Package] {
  p not in Resolver.installed
  Resolver.installed' = candidate[p]
}

pred guardedInstall[p: Package] {
  install[p]
  complete[candidate[p]]
}

pred stutter { Resolver.installed' = Resolver.installed }

pred legacyBehavior { always (stutter or (some p: Package | install[p])) }
pred guardedBehavior { always (stutter or (some p: Package | guardedInstall[p])) }

pred fixture {
  some disj app, lib1, lib2: Package {
    Package = app + lib1 + lib2
    app.name = App and app.version = V1
    lib1.name = Lib and lib1.version = V1
    lib2.name = Lib and lib2.version = V2
    requires = app -> lib1
  }
}

pred versionClash {
  some p: Package, d: p.^requires, r: Package |
    r != d and r.name = d.name
}

findShape: run { versionClash } for exactly 3 Package, 1 steps

fixtureBreaks: check {
  (fixture and legacyBehavior) implies always complete[Resolver.installed]
} for exactly 3 Package, 1..4 steps

inferredBreaks: check {
  legacyBehavior implies always complete[Resolver.installed]
} for exactly 3 Package, 1..4 steps

guardedPreserves: check {
  guardedBehavior implies always complete[Resolver.installed]
} for exactly 3 Package, 1..4 steps

guardedCanInstall: run {
  versionClash
  guardedBehavior
  eventually (some p: Resolver.installed | some p.^requires)
} for exactly 3 Package, 1..4 steps
