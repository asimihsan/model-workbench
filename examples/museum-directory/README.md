# Which update comes after a directory snapshot?

A museum kiosk receives a directory snapshot, then follows the stream
of changes. The north gallery can open while the snapshot is in
transit. The position that travels with the snapshot determines
whether the kiosk sees that opening.

## Run the checks

Build the [Workbench CLI](../../README.md#check-it-from-the-terminal)
from the repository root. Run these commands from that root to check
the declared outcomes and replay their witnesses.

```sh
export PATH="$PWD/target/release:$PATH"
cd examples/museum-directory
traces=$(mktemp -d)
model-workbench check museum_directory.model --all \
  --trace-dir "$traces"
model-workbench replay museum_directory.model \
  "$traces/AdvertiseCurrentHead-ContentMatchesPosition.trace.json"
model-workbench replay museum_directory.model \
  "$traces/AdvertiseCurrentHead-OpeningAppears.trace.json"
model-workbench replay museum_directory.model \
  "$traces/AdvertiseSnapshotPosition-RecoveredInTransit.trace.json"
```

## Read the witnesses

1. `capture` takes the directory and its stream position together.
   `openGallery` then adds one event while the snapshot is in transit.
2. In **AdvertiseCurrentHead**, `install` uses the newer position with
   the older contents. The kiosk claims it has processed the opening
   while the directory still shows the gallery closed. In the
   eventual-visibility witness, the kiosk stays in that state.
3. In **AdvertiseSnapshotPosition**, installation records the position
   captured with the contents. `applyTail` can then process the opening
   and advance both the displayed contents and position.

The invariant compares the installed directory with its own position.
The temporal check asks whether a captured directory eventually shows
the committed opening. It assumes weak fairness for installation and
applying the tail. The recovery query requires an opening during
transfer and a kiosk that has applied it. The model uses one gallery
opening and a retained stream.

**Try a change.** Remove the weak fairness assumption for
`applyTail`. Predict whether the position invariant still holds and
whether the opening must eventually appear.
