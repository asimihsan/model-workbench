// Keep only the fixed public exercise's validated milestones. Never import workspace data.
export function guidedResults(steps, limit) {
  let rows = [];
  const emit = detail => document.dispatchEvent(new CustomEvent("guided-summary", {detail}));
  return {
    hide() { emit(""); },
    reset() { rows = []; emit(""); },
    record(index, message, budget, complete) {
      if (index !== rows.length || ![limit, "1"].includes(budget)) return;
      const prefix = index === 5 || index === 6 ? "delivery disabled" : "original model";
      const row = "### " + steps[index][0] + "\n\n" + prefix + (complete ? " · work limit " + budget : " · unresolved") +
        "\n\n" + message.split("\n").map(line => "    " + line).join("\n");
      const combined = [...rows, row];
      if (complete) rows = combined;
      emit("\n## Guided Rollback results from this browser session\n\n" + combined.join("\n\n") + "\n");
    }
  };
}
