// Exercise the shipped registration and compare every policy to direct WASM.
export async function checkPolicy(page, source) {
  await page.evaluate(async source => {
    const api = document.modelContext;
    const tool = (await api.getTools()).find(tool => tool.name === "model_workbench_check");
    const engine = await import("./pkg/engine.js");
    await engine.default();
    const session = new engine.WorkbenchSession();
    async function invoke(args) {
      const result = await api.executeTool(tool,args);
      return typeof result === "string" ? JSON.parse(result) : result;
    }
    const args = {source,scenario:"fifo",property:"ConvergedWhenQuiescent",work_limit:"5000000"};
    // A DAG admits structured search. Its independent Boolean gives projection
    // an unread axis. Rollback admits neither request.
    const dag = {source:"model G { sig V const edges: Rel<V,V> const unused: Bool fact Dag = acyclic(edges) predicate Pick = true scenario S {scope V = exactly 2} find instance Pick in S }",
      scenario:"S",property:"Pick"};
    for (const generation of ["auto","generic","structured","projected"]) {
      for (const execution of ["auto","enumerate"]) {
        for (const work_limit of ["0","50000"]) {
          const options = {generation,execution,work_limit};
          const answer = await invoke({...dag,...options});
          const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",...dag,options})));
          if (!raw.ok || answer.outcome !== (work_limit === "0" ? "cutoff" : "instance_found") ||
              answer.status !== (work_limit === "0" ? "cutoff" : "checked") ||
              answer.generation !== generation || answer.execution.mode !== execution ||
              answer.stats.work !== raw.report.stats.work || answer.engine !== raw.report.engine ||
              answer.coverage !== raw.report.coverage) throw Error("Generation or execution policy lost");
          if (work_limit !== "0" && (answer.engine !== (generation === "generic" ? "generic" : "structured") ||
              answer.coverage !== (generation === "projected" ? "projected" : "labeled"))) {
            throw Error("Wrong generator or coverage");
          }
        }
      }
    }
    const {generationMatches} = await import("./tool-evidence.js");
    for (const [generation,work_limit,opposite] of [["structured","17","generic"],["generic","5","structured"]]) {
      const options = {generation,work_limit};
      const {report} = JSON.parse(session.execute(JSON.stringify({operation:"check",...dag,options})));
      if (report.outcome !== "cutoff" || report.engine !== generation || report.stats.candidates_started !== "1" ||
          !generationMatches(generation,report)) throw Error("Expected a cutoff after the first candidate started");
      if (generationMatches(opposite,report)) throw Error("Cutoff hid a swapped generator: "+generation);
    }
    const noUnused = await invoke({...dag,source:dag.source.replace("const unused: Bool ",""),
      generation:"projected",work_limit:"50000"});
    if (noUnused.outcome !== "instance_found" || noUnused.coverage !== "labeled") {
      throw Error("A fully read model has no axes to project: "+noUnused.status);
    }
    for (const generation of ["projected","structured"]) {
      const answer = await invoke({...args,generation});
      if (answer.status !== "diagnostic" || answer.kind !== "unsupported") throw Error("Silent generator fallback");
    }
    // The only initial state is off. The first flip violates Off in both
    // modes, but only automatic execution uses a certified next state.
    for (const execution of ["auto","enumerate"]) {
      const flip = await invoke({execution,scenario:"S",property:"Off",work_limit:"50000",
        source:"model Switch { var on: Bool init { on == false } action flip() where { on' == not on } invariant Off = not on scenario S {} check Off in S }"});
      if (flip.outcome !== "violation" || flip.execution.direct_actions !== Number(execution === "auto") ||
          flip.execution.direct_initialization !== (execution === "auto")) throw Error("Wrong relational plan");
    }
    const reference = await invoke({...args,execution:"enumerate"});
    if (reference.outcome !== "holds" || reference.execution.direct_actions !== 0 ||
        reference.execution.direct_initialization !== false) throw Error("Expected enumerative execution");
  },source);
}
