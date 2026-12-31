# Print shop recovery

[Try the scheduling exercise](#print-assumptions) to see whether the printer
can miss a bell and still finish every order.

```{workbench-examples} print-shop
```

(print-assumptions)=
## Drop one assumption at a time

If the printer can inspect the ledger, must we also assume fair bell
handling? Predict which scheduling rule you can remove while every
order still prints. Then test your prediction. The shop takes up to
two orders, a poster and a map, and can lose power once.

```{raw} html
<section id="print-lab" aria-label="Test scheduling rules in Print Shop" hidden>
  <div class="fence-controls">
    <button type="button" id="print-run">Test the three scheduling rules</button>
    <button type="button" id="print-stop" hidden>Cancel</button>
    <span role="status"></span>
  </div>
  <ul id="print-detail" aria-label="Checked changes and replayed steps" tabindex="-1" hidden></ul>
</section>
```

{workbench}`Open the scheduling check in Print Shop <print-shop#relaxation-heading>`.
The link selects `RoutineInspection` and `AllOrdersPrinted`. Choose
**Scheduling rules**, then **Test one assumption at a time**.
Look for a rule you can drop while the guarantee still holds. Each check
starts from the same baseline. The results don't tell you whether you can
drop several rules together.

Choose **Show failure · Drop LedgerInspection**. Workbench reruns the
comparison and shows the missed bell in the replay. Choose **Save
matching source** and **Save matching trace**. Keep the files together.
The trace belongs to the edited model. Your original source stays open.

To save all the counterexamples at once, build the CLI from the repository root with
`cargo build --release -p model-workbench-cli`. Run the relaxation
experiment on the bundled model using a fresh evidence directory.

```sh
target/release/model-workbench fairness examples/print-shop/print_shop.model \
  --scenario RoutineInspection --property AllOrdersPrinted --relax \
  --trace-dir print-shop-relaxation
```

| Assumption removed | All orders eventually print |
| --- | --- |
| None | Holds |
| `Warmup` | Violation |
| `BellHandling` | Holds |
| `LedgerInspection` | Violation |

The bell-handling label covers both jobs. Even without fair bell
handling, the printer can recover missed notifications through fair
inspection after warm-up. Removing either of those remaining
assumptions permits a stuck order.

The command saves a derived model and verified trace for each
violation. Replay the printed model and trace paths together.

## Which fairness assumptions suffice?

The tutorial scenarios change how the printer handles its bookmark,
scans orders, and inspects the ledger. To compare fairness alone, hold
those choices fixed. The companion saves the bookmark at opening,
scans unread pages in order, and enables inspection. Only the
assumptions about scheduling change.

List four Boolean coordinates in this order. A `1` adds weak fairness
for that action. Weak fairness requires a continuously enabled action
to eventually run.

| Coordinate | Action |
| --- | --- |
| Warm-up | `finishWarmup()` |
| Poster bell | `hearBell(Poster)` |
| Map bell | `hearBell(Map)` |
| Inspection | `inspect()` |

From the repository root, build the CLI and write a separate model.
The generator adds all 16 settings and leaves the tutorial file intact.

```sh
cargo build --release -p model-workbench-cli
cargo run --quiet -p model-workbench --example print_shop_settings \
  > print-shop-settings.model
```

Run the comparison in a fresh trace directory. Each scenario name ends
in a mask whose warm-up, poster, map, and inspection bits have weights
1, 2, 4, and 8. The CLI compares the coordinates component by component.

```sh
"${CARGO_TARGET_DIR:-target}/release/model-workbench" fairness print-shop-settings.model \
  --property AllOrdersPrinted --trace-dir print-shop-traces \
  --setting SensitivityGround0=0,0,0,0 \
  --setting SensitivityGround1=1,0,0,0 \
  --setting SensitivityGround2=0,1,0,0 \
  --setting SensitivityGround3=1,1,0,0 \
  --setting SensitivityGround4=0,0,1,0 \
  --setting SensitivityGround5=1,0,1,0 \
  --setting SensitivityGround6=0,1,1,0 \
  --setting SensitivityGround7=1,1,1,0 \
  --setting SensitivityGround8=0,0,0,1 \
  --setting SensitivityGround9=1,0,0,1 \
  --setting SensitivityGround10=0,1,0,1 \
  --setting SensitivityGround11=1,1,0,1 \
  --setting SensitivityGround12=0,0,1,1 \
  --setting SensitivityGround13=1,0,1,1 \
  --setting SensitivityGround14=0,1,1,1 \
  --setting SensitivityGround15=1,1,1,1
```

Masks 9, 11, 13, and 15 satisfy `AllOrdersPrinted`. Only mask 9 is
`minimal_among_listed`. It requires warm-up and ledger inspection,
and leaves bell handling unconstrained by fairness. A bell can
disappear before its handler runs. Inspection can still find the
unread order in the ledger once the printer is ready.

Replay mask 8 to examine an order waiting without a fair warm-up.
Replay mask 1 to examine an order waiting without fair inspection.
Each trace records its original scenario and is bound to the
generated source. Supply that source to replay.

```sh
"${CARGO_TARGET_DIR:-target}/release/model-workbench" replay print-shop-settings.model \
  print-shop-traces/09-SensitivityGround8.trace.json
"${CARGO_TARGET_DIR:-target}/release/model-workbench" replay print-shop-settings.model \
  print-shop-traces/02-SensitivityGround1.trace.json
```

The conclusion covers these listed settings, the fixed shop policy,
and the finite model. The property asks whether every placed order
eventually prints. No order placement is required.
