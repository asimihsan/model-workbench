import assert from "node:assert/strict";

export async function checkScenarios(page,source) {
  const answers=await page.evaluate(async source=>{
    const api=document.modelContext;
    const tools=await api.getTools();
    async function invoke(name,args) {
      const result=await api.executeTool(tools.find(t=>t.name==="model_workbench_"+name),args);
      return typeof result==="string"?JSON.parse(result):result;
    }
    const args={source,property:"ConvergedWhenQuiescent",scenarios:["reorderable","fifo"],
      solver:"auto",work_limit:"2500000"};
    const compare=patch=>invoke("compare_scenarios",{...args,...patch});
    const pair=await compare({});
    // An adapter must not reverse the question or hide a binding change.
    const Native=Worker;
    for (const field of ["baseline","changes"]) {
      let edited=false;
      window.Worker=class extends Native {
        constructor(...args) {
          super(...args);
          if (field==="changes") this.addEventListener("message",({data})=>{
            if (data.rows?.[1]?.changes?.bindings?.[0]==="order") {
              data.rows[1].changes.bindings=[];
              edited=true;
            }
          });
        }
        postMessage(input,...args) {
          if (field==="baseline" && input.operation==="compare_scenarios") {
            input.scenarios.reverse();
            edited=true;
          }
          return super.postMessage(input,...args);
        }
      };
      try {
        if ((await compare({})).status!=="execution_error" || !edited)
          throw Error("Missing scenario substitution control: "+field);
      } finally {window.Worker=Native;}
    }
    const model=`model Delivery {
      const enabled: Bool
      var done: Bool
      init { not done }
      action finish() when enabled and not done { done := true }
      invariant Pending = not done
      scenario Free {}
      scenario On extends Free { bind enabled = true }
      scenario Off extends Free { bind enabled = false }
      check Pending in Free
      check Pending in On
      check Pending in Off
    }`;
    const replay=pair.rows?.[0].report?.trace && await invoke("replay",
      {source,trace:pair.rows[0].report.trace,work_limit:args.work_limit});
    const many=Array.from({length:32},(_,i)=>"Copy"+i);
    const repeated=source.slice(0,source.indexOf("  find reachable"))+
      many.map(name=>"scenario "+name+" extends reorderable {}\ncheck ConvergedWhenQuiescent in "+name+"\n").join("")+"}";
    return {pair,replay,
      crowded:await compare({source:repeated,scenarios:many,work_limit:"150000"}),
      identical:await compare({source:repeated,scenarios:many.slice(0,2)}),
      missing:await compare({scenarios:["fifo","unknown","reorderable"],work_limit:"100000"}),
      inverse:await compare({scenarios:["fifo","reorderable"]}),
      changed:await compare({source:source.replace("scope Device = {bus}","scope Device = {bus, car}")
        .replace("bind order = Reorderable","scope Device = {bus} bind order = Reorderable")}),
      free:await compare({source:model,scenarios:["Free","On","Off"],property:"Pending",work_limit:"100000"}),
      unknown:await compare({scenarios:["missing","fifo","reorderable"],work_limit:"100000"}),
      zero:await compare({work_limit:"0"}),over:await compare({work_limit:"2500001"})};
  },source);
  const {pair,inverse,changed,free,unknown,zero,over,replay}=answers;
  assert.equal(answers.crowded.status,"output_limit");
  assert(!("rows" in answers.crowded));
  assert.deepEqual(answers.identical.rows[1].changes,{scope:[],bindings:[]});
  assert.equal(answers.missing.status,"incomplete");
  assert.equal(answers.missing.rows[1].changes,null);
  assert.deepEqual(answers.missing.rows[2].changes.bindings,["order"]);
  assert.equal(pair.status,"checked");
  assert.equal(pair.baseline,"reorderable");
  assert.deepEqual(pair.rows.map(row=>row.report.result.verdict),["violation","holds"]);
  assert.deepEqual(pair.rows.map(row=>row.changes),[{scope:[],bindings:[]},{scope:[],bindings:["order"]}]);
  assert.deepEqual(inverse.rows.map(row=>row.report),pair.rows.map(row=>row.report).reverse());
  assert.equal(replay.status,"valid_replay");
  assert.deepEqual(changed.rows[1].changes.scope,["Device"]);
  assert.equal(free.status,"checked");
  assert.deepEqual(free.rows.map(row=>row.changes.bindings),[[],["enabled"],["enabled"]]);
  assert.deepEqual(free.rows.map(row=>row.report.result.verdict),["violation","violation","holds"]);
  assert.equal(unknown.status,"incomplete");
  assert.deepEqual(unknown.rows.map(row=>row.changes),[null,null,null]);
  assert.deepEqual(unknown.rows.map(row=>row.status),["diagnostic","checked","checked"]);
  assert.equal(zero.status,"incomplete");
  assert.deepEqual(zero.rows.map(row=>row.status),["cutoff","cutoff"]);
  assert.deepEqual(zero.rows[1].changes.bindings,["order"]);
  assert.equal(over.status,"batch_limit");
  assert(!("rows" in over));
}

// A hold has no trace to reveal a substituted fixed input. Keep the
// same query identity and change only the FIFO binding after WASM.
export async function checkScenarioDrift(page,source) {
  const path="**/workbench/tool-worker.js";
  const corrupt=async route=>{
    const worker=await route.fetch();
    await route.fulfill({response:worker,body:await worker.text()+`
      const executeOriginal = WorkbenchSession.prototype.execute;
      WorkbenchSession.prototype.execute = function(input) {
        const raw = executeOriginal.call(this,input);
        const row = JSON.parse(raw);
        if (row.report?.kind==="study_safety_batch_v1") {
          // An otherwise valid group with a false activation count.
          row.report.shared_groups="0";
          return JSON.stringify(row);
        }
        if (row.report?.result?.selection?.scenario!=="fifo") return raw;
        const binding=row.report.result.selection.bindings.find(b=>b.name==="order");
        if (binding?.value?.value?.name!=="Fifo") return raw;
        binding.value.value.name="Reorderable";
        return JSON.stringify(row);
      };`});
  };
  await page.context().route(path,corrupt);
  try {
    const accepted=await page.evaluate(async source=>{
      const api=document.modelContext;
      const tools=await api.getTools();
      const accepted=[];
      for (const [name,selection] of [
        ["check_verified",{scenario:"fifo",property:"ConvergedWhenQuiescent"}],
        ["check_all",{scenarios:["fifo"],properties:["ConvergedWhenQuiescent"]}],
        ["check_all",{source:source.replace("invariant Converged","invariant Defined = true\ninvariant Converged")
          .replace(/}\s*$/, "check Defined in reorderable\n}"),
          scenarios:["reorderable"],properties:["ConvergedWhenQuiescent","Defined"]}],
        ["compare_scenarios",{scenarios:["reorderable","fifo"],property:"ConvergedWhenQuiescent"}]
      ]) {
        const tool=tools.find(t=>t.name==="model_workbench_"+name);
        const raw=await api.executeTool(tool,{source,...selection,solver:"auto",work_limit:"2000000"});
        const result=typeof raw==="string"?JSON.parse(raw):raw;
        if(result.status!=="execution_error") accepted.push([name,result.status,result.rows?.at(-1)?.changes]);
      }
      return accepted;
    },source);
    assert.deepEqual(accepted,[]);
  } finally {await page.context().unroute(path,corrupt);}
}
