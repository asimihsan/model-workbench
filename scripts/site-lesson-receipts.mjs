import assert from "node:assert/strict";

// A check and replay can agree with each other and still disagree with the
// actual trace. Corrupt both after verification and leave the trace intact.
export async function rejectUnboundLesson(page,expect,button,lab,output,field="action") {
  await page.evaluate(refreshLessonSummaries);
  await page.evaluate(field=>{
    window.swapReceipt = {worker:Worker,count:0};
    window.Worker = class extends Worker {
      constructor(...args) {
        super(...args);
        this.addEventListener("message",({data})=>{
          if (data.status === "checked" && data.report?.kind === "verified_check") {
            const {result} = data.report;
            if (field === "property") result.selection.property = "Another";
            else if (field === "work") result.evidence.stats.work = "5000001";
            else result.evidence.witness.steps[0].action = "unverified";
          } else if (field === "action" && data.status === "valid_replay") {
            data.report.witness.steps[0].action = "unverified";
          } else return;
          window.swapReceipt.count++;
        });
      }
    };
  },field);
  try {
    await button.click();
    await expect(lab.getByRole("status")).not.toContainText("Checking",{timeout:35000});
    await expect(lab.getByRole("status")).toContainText(/Unresolved|Could not verify/,{timeout:500});
    assert.equal(await page.evaluate(()=>window.swapReceipt.count),field==="action"?2:1);
    await expect(output).toBeHidden();
    await expect(page.locator(".page-copy details")).toBeHidden();
    await expect(page.locator(".page-copy pre")).toBeEmpty();
  } finally {
    await page.evaluate(()=>{window.Worker=window.swapReceipt.worker; delete window.swapReceipt;});
  }
}

// Install before a lesson's deliberate message edits. Preserve a matching
// transport digest so a missing lesson-specific check still fails the test.
// Workers are single-use. The wrapper sits immediately before the page's
// original handler, after any test listeners or replacement handler.
export function refreshLessonSummaries() {
  if (window.refreshingSummaries) return;
  window.refreshingSummaries = true;
  window.Worker = class extends Worker {
    postMessage(input,...args) {
      this.question ??= JSON.stringify(input);
      return super.postMessage(input,...args);
    }
    get onmessage() { return super.onmessage; }
    set onmessage(receive) {
      if (this.onmessage) { super.onmessage = receive; return; }
      super.onmessage = async event=>{
        const {summary_sha256,...result} = event.data;
        if (summary_sha256) {
          if (this.substitution) this.substitution.refreshed = true;
          const bytes = new TextEncoder().encode(this.question+"\n"+JSON.stringify(result));
          const hash = await crypto.subtle.digest("SHA-256",bytes);
          event.data.summary_sha256 = Array.from(new Uint8Array(hash),
            b=>b.toString(16).padStart(2,"0")).join("");
        }
        receive.call(this,event);
      };
    }
  };
}
