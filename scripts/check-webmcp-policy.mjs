// Exercise the shipped registration and compare every policy to direct WASM.
export async function checkPolicy(page, source, packages, fair) {
  await page.evaluate(async ({source,packages,fair}) => {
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
    // Keep the ordinary search policy while carrying its exact witness to replay.
    const replay = (await api.getTools()).find(t => t.name === "model_workbench_replay");
    for (const [query,expected] of [
      [args,"holds"],
      [{...args,work_limit:"0"},"cutoff"],
      [{...args,scenario:"reorderable",execution:"enumerate"},"violation"],
      [{...args,property:"Quiescent"},"found"],
      [{...args,source:fair,scenario:"Weak",property:"NoStarvation"},"violation"]
    ]) {
      const {source,scenario,property,work_limit,execution="auto"} = query;
      const answer = await invoke({...query,include_trace:true});
      const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",source,scenario,property,
        options:{work_limit,execution}})));
      if (answer.outcome !== expected || !raw.ok || answer.trace !== raw.report.trace ||
          answer.stats.work !== raw.report.stats.work) throw Error("Ordinary trace or accounting changed");
      if (expected === "violation" || expected === "found") {
        const reply = await api.executeTool(replay,{source,trace:answer.trace,work_limit});
        const result = typeof reply === "string" ? JSON.parse(reply) : reply;
        if (result.status !== "valid_replay" || result.report.selection.property !== property ||
            result.report.selection.scenario !== scenario) throw Error("Ordinary trace did not replay");
      } else if (answer.trace !== null) throw Error("Unexpected execution");
    }
    if (Object.hasOwn(await invoke({...args,scenario:"reorderable"}),"trace") ||
        Object.hasOwn(await invoke({...args,include_trace:false}),"trace")) throw Error("Summary changed");
    // A genuine trace from a different successful query must not be
    // accepted under the original selection at the final Worker boundary.
    const {receiptResult} = await import("./tool-evidence.js");
    const digest = async text => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",
      new TextEncoder().encode(text))),b=>b.toString(16).padStart(2,"0")).join("");
    const req={operation:"check",source,property:args.property,scenario:"reorderable",include_trace:true,
      options:{work_limit:args.work_limit,generation:"auto",execution:"auto"}};
    const raw=session.execute(JSON.stringify(req));
    const presentation_sha256=session.presentation_sha256();
    const original=await receiptResult({raw,presentation_sha256},req);
    if (original.outcome!=="violation") throw Error("Missing ordinary receipt");
    const other=JSON.parse(session.execute(JSON.stringify({...req,scenario:"fifo",property:"Quiescent"})));
    for (const edit of [
      r=>{r.trace=other.report.trace;},
      r=>{r.trace=null;},
      r=>{r.selection.bindings=other.report.selection.bindings;},
      r=>{r.work_limit="1";}
    ]) {
      const copy=JSON.parse(raw);
      edit(copy.report);
      for (const hash of [presentation_sha256,await digest(JSON.stringify(copy))]) {
        let refused=false;
        try {await receiptResult({raw:JSON.stringify(copy),presentation_sha256:hash},req);}
        catch {refused=true;}
        if (!refused) throw Error("Accepted exchanged ordinary evidence");
      }
    }
    // Both witnesses replay against this query, but the second is from
    // a different free choice. Only the original is evidence for this run.
    const free={...req,scenario:"S",property:"Bad",source:`model Test {
      const choice: Bool var x: Bool init { x == choice }
      invariant Bad = x action advance() when x { x := false }
      predicate Pick = choice scenario S {} check Bad in S find instance Pick in S }`};
    const first=JSON.parse(session.execute(JSON.stringify(free)));
    const pick=JSON.parse(session.execute(JSON.stringify({...free,include_trace:false,property:"Pick"})));
    const pinned=JSON.parse(session.execute(JSON.stringify({operation:"check_pinned",source:free.source,
      property:"Bad",scenario:"S",instance:pick.report.instance_artifact,options:free.options})));
    if (first.report.stats.named_edges!=="0" || JSON.parse(pinned.report.trace).payload.witness.steps.length!==1)
      throw Error("Missing free choice control");
    first.report.trace=pinned.report.trace;
    const swapped=JSON.stringify(first);
    const accepted=await receiptResult({raw:swapped,presentation_sha256:await digest(swapped)},free)
      .then(()=>true,()=>false);
    if (accepted) throw Error("Accepted another configuration's trace");
    const large = n => ({...args,scenario:"reorderable",include_trace:true,
      source:source.replaceAll("pending","pending"+"x".repeat(n))});
    const exact = await invoke(large(11974));
    if (exact.outcome !== "violation" || new TextEncoder().encode(JSON.stringify(exact)).length !== 65536 ||
        (await invoke(large(11975))).status !== "output_limit" ||
        (await invoke({...large(11975),include_trace:false})).stats.work !== exact.stats.work) {
      throw Error("Ordinary trace boundary");
    }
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
    const placement = {source:`model ReplicaPlacement {
  sig Replica
  enum Zone { East, West }
  enum Slot { First, Second }
  const zone: TotalMap<Replica,Zone>
  const slot: TotalMap<Replica,Slot>
  fact SeparateSlots = allDistinct(zone,slot)
  predicate SeparateZones = allDistinct(zone)
  scenario Pair { scope Replica = exactly 2 }
  scenario Trio { scope Replica = exactly 3 }
  find instance SeparateZones in Pair
  find instance SeparateZones in Trio
}`,property:"SeparateZones"};
    // Three replicas cannot occupy three different zones. Count all ways
    // to place them in four distinct slots, then forget replica names.
    const assignments = [];
    for (let a=0;a<4;a++) for (let b=0;b<4;b++) for (let c=0;c<4;c++) {
      if (new Set([a,b,c]).size === 3) assignments.push([a,b,c]);
    }
    const representatives = new Set(assignments.map(rows => rows.sort().join(",")));
    const keys = ["zone","slot"];
    for (const options of [{},{canonical_keys:keys},{canonical_keys:[...keys].reverse()}]) {
      const answer = await invoke({...placement,scenario:"Trio",work_limit:"50000",...options});
      const canonical = !!options.canonical_keys;
      if (answer.outcome !== "instance_not_found" ||
          answer.coverage !== (canonical ? "representatives" : "labeled") ||
          answer.stats.admissible_instances !== String(canonical ? representatives.size : assignments.length) ||
          JSON.stringify(answer.canonical_keys) !== JSON.stringify(options.canonical_keys)) {
        throw Error("Incorrect replica placement count or identity");
      }
    }
    // Counts alone cannot distinguish the two orders. Derive a tight
    // budget from direct WASM, then check the tool respects both orders.
    const orders = [keys,[...keys].reverse()].map(order => {
      const raw = JSON.parse(session.execute(JSON.stringify({operation:"check",...placement,
        scenario:"Trio",options:{work_limit:"50000",symmetry:{keys:order}}})));
      if (raw.report.outcome !== "instance_not_found") throw Error("Incomplete placement control");
      return {order,work:Number(raw.report.stats.work)};
    });
    const limit = Math.min(...orders.map(row => row.work));
    if (orders[0].work === orders[1].work) throw Error("Need a placement control that distinguishes key order");
    for (const {order,work} of orders) {
      const answer = await invoke({...placement,scenario:"Trio",canonical_keys:order,work_limit:String(limit)});
      if (answer.outcome !== (work === limit ? "instance_not_found" : "cutoff")) {
        throw Error("Canonical key order changed at the completion boundary");
      }
    }
    const pair = {...placement,scenario:"Pair",work_limit:"50000",canonical_keys:keys};
    if ((await invoke(pair)).outcome !== "instance_found" ||
        (await invoke({...pair,work_limit:"0"})).status !== "cutoff" ||
        (await invoke({...pair,generation:"projected"})).kind !== "unsupported") throw Error("Canonical controls");
    const catalog = {source:packages,scenario:"inferred",property:"VersionClash",work_limit:"5000000"};
    const clash = await invoke({...catalog,canonical_keys:["name","version"]});
    if (clash.outcome !== "instance_found" || clash.coverage !== "representatives" ||
        (await invoke({...catalog,canonical_keys:["name"]})).kind !== "unsupported") throw Error("Package identity");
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
  },{source,packages,fair});

  // Substitute a genuine opposite-order result inside the isolated tool.
  const path = "**/workbench/tool-worker.js";
  const reverse = async route => {
    const worker = await route.fetch();
    const script = await worker.text();
    const original = "session.execute(JSON.stringify(request))";
    if (!script.includes(original)) throw Error("Missing tool execution");
    await route.fulfill({response:worker,body:script.replaceAll(original,
      "session.execute(JSON.stringify({...request,options:{...request.options,symmetry:{keys:['version','name']}}}))")});
  };
  await page.context().route(path,reverse);
  try {
    const answer = await page.evaluate(async source => {
      const api = document.modelContext;
      const tool = (await api.getTools()).find(t => t.name === "model_workbench_check");
      const raw = await api.executeTool(tool,{source,scenario:"inferred",property:"VersionClash",
        work_limit:"5000000",canonical_keys:["name","version"]});
      return typeof raw === "string" ? JSON.parse(raw) : raw;
    },packages);
    if (answer.status !== "execution_error") throw Error("Accepted a reversed canonical result");
  } finally {
    await page.context().unroute(path,reverse);
  }
}
