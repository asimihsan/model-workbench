// Retain the exact request identity but corrupt a nested observation after WASM.
export async function checkCoverage(page, source, backup) {
  const path = "**/workbench/tool-worker.js";
  const corrupt = async route => {
    const worker = await route.fetch();
    const script = await worker.text();
    const anchor = "const report = response.report;";
    if (!script.includes(anchor)) throw Error("Missing coverage response");
    await route.fulfill({response:worker,body:script.replace(anchor,anchor+`
      if (request.operation === "invariant_coverage") {
        if (report.verdict === "cutoff") {
          report.actions.rows[0].finding = "disabled";
        } else if (request.work_limit === "4999999") {
          report.actions.rows.pop();
        } else if (request.work_limit === "4999998") {
          report.branches.sites = [];
        } else {
          report.branches.sites[0].entered = [true];
        }
      } else if (request.operation === "pending_coverage") {
        const row = report.rows.find(row => row.action === "connectionDrops");
        if (request.work_limit === "4999999") row.action = "differentAction";
        else row.discharging = "1";
      }`)});
  };
  await page.context().route(path,corrupt);
  try {
    await page.evaluate(async ({source,backup}) => {
      const api = document.modelContext;
      const tools = await api.getTools();
      const invariant = {source,scenario:"fifo",property:"ConvergedWhenQuiescent"};
      for (const [name,args] of [
        ["invariant_coverage",{...invariant,work_limit:"1"}],
        ["invariant_coverage",{...invariant,work_limit:"5000000"}],
        ["invariant_coverage",{...invariant,work_limit:"4999999"}],
        ["invariant_coverage",{...invariant,work_limit:"4999998"}],
        ["pending_coverage",{source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"4999999"}],
        ["pending_coverage",{source:backup,scenario:"Standard",property:"BackupFinishes",work_limit:"5000000"}]
      ]) {
        const raw = await api.executeTool(tools.find(t => t.name === "model_workbench_"+name),args);
        const answer = typeof raw === "string" ? JSON.parse(raw) : raw;
        if (answer.status !== "execution_error") throw Error("Accepted inconsistent "+name+" at "+args.work_limit+" as "+answer.status);
      }
    },{source,backup});
  } finally {
    await page.context().unroute(path,corrupt);
  }
}
