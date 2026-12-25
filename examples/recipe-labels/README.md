# When can a label point to a new recipe?

A kitchen display gets recipes and labels from separate update streams.
One label refers to the second edition of a recipe. The label can
arrive while the display still has the first edition. A later notice
changes the kitchen hours and needs no recipe.

## Run the checks

Build the [Workbench CLI](../../README.md#check-it-from-the-terminal)
from the repository root. Run these commands from that root to check
the declared outcomes and replay their witnesses.

```sh
export PATH="$PWD/target/release:$PATH"
cd examples/recipe-labels
traces=$(mktemp -d)
model-workbench check recipe_labels.model --all --trace-dir "$traces"
model-workbench replay recipe_labels.model \
  "$traces/PublishImmediately-ReferenceValid.trace.json"
model-workbench replay recipe_labels.model \
  "$traces/BufferLabel-BufferedLabelAppears.trace.json"
model-workbench replay recipe_labels.model \
  "$traces/RecipeArrives-HoursWhileWaiting.trace.json"
model-workbench replay recipe_labels.model \
  "$traces/RecipeArrives-ReleasedLabel.trace.json"
```

## Read the witnesses

- **Publish immediately.** The label becomes visible before the
  required recipe arrives. Its reference fails the invariant.
- **Buffer the label.** The label only becomes visible once the
  required edition is present. Weak fairness for `releaseLabel`
  guarantees release after the edition arrives. In the waiting loop,
  the recipe never arrives, leaving the label buffered forever.
- **Also assume recipe delivery.** Weak fairness for `receiveEdition`
  makes the continuously enabled delivery eventually happen. One
  reachability witness shows the hours notice displayed while the label
  waits for the second edition. Another shows a buffered label
  released after the edition arrives.

Delivery within the label stream still brings the label before the
hours notice. The display can publish the notice first because it is
independent. The model covers one recipe update, one dependent label,
and one independent notice.

**Try a change.** Require the label to be visible before
`receiveHours` can run. Predict what happens to the
`HoursWhileWaiting` reachability check, then check your prediction.
