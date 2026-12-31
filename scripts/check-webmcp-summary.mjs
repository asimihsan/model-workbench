// Substitute a result after Worker validation, then send a different real
// query behind the caller's back. Neither may answer the original question.
export async function checkSummary(page,source) {
  await page.evaluate(async source=>{
    const api = document.modelContext;
    const tool = (await api.getTools()).find(t=>t.name==="model_workbench_check_verified");
    const Native = Worker;
    const accepted = [];
    let mutations = 0;
    for (const field of ["reply","question","in-place","nested"]) {
      window.Worker = class extends Native {
        constructor(...args) {
          super(...args);
          if (field==="reply") this.addEventListener("message",({data})=>{
            if (data.report?.result?.verdict==="holds") {
              data.report.result.verdict="violation";
              mutations++;
            }
          });
        }
        postMessage(input,...args) {
          if (input.operation==="check_verified" && field!=="reply") {
            if (field==="question") input = {...input,scenario:"reorderable"};
            else if (field==="nested") input.options.work_limit = "1";
            else input.scenario = "reorderable";
            mutations++;
          }
          return super.postMessage(input,...args);
        }
      };
      try {
        const raw = await api.executeTool(tool,{source,scenario:"fifo",property:"ConvergedWhenQuiescent",
          solver:"auto",work_limit:"5000000"});
        const result = typeof raw === "string" ? JSON.parse(raw) : raw;
        if (result.status!=="execution_error") accepted.push([field,result.status,result.report?.result?.verdict]);
      } finally {window.Worker = Native;}
    }
    if (mutations!==4) throw Error("Missed summary substitutions");
    if (accepted.length) throw Error("Accepted substituted answers "+JSON.stringify(accepted));
  },source);
}
