import { workspaceSourceDigest } from "./rollback-workspace.js";

const decimal = value => typeof value === "string" && /^(0|[1-9][0-9]{0,19})$/.test(value);

export async function verifyLessonReplay(request, report) {
  if (report?.kind !== "replay" || report.trace_sha256 !== await workspaceSourceDigest(request.trace)
      || !decimal(report.work) || BigInt(report.work) > BigInt(request.work_limit)) {
    throw Error("Unexpected replay evidence.");
  }
}

// The guided exercise knows the exact implication and the delivery guard.
export async function coverageSummary(request, report, enabled) {
  const condition = "Quiescent implies running == intent";
  const source = new TextEncoder().encode(request.source);
  const [site] = report.branches?.sites ?? [];
  const deliveries = report.actions?.rows?.filter(row => row.action === "deliver");
  const delivery = deliveries?.[0];
  if (report.kind !== "invariant_coverage_v1" || report.scenario !== request.scenario
      || report.property !== request.property || report.source_sha256 !== await workspaceSourceDigest(request.source)
      || request.work_limit !== report.work_limit || !decimal(report.work)
      || BigInt(report.work) > BigInt(request.work_limit)) throw Error("Unexpected coverage identity.");
  if (report.verdict === "cutoff") return;
  if (report.verdict !== "holds" || report.states !== (enabled ? "6" : "3")
      || report.branches.status !== "observed" || report.branches.exhaustive !== true
      || report.branches.sites.length !== 1 || site.kind !== "implication"
      || !Number.isSafeInteger(site.start) || !Number.isSafeInteger(site.end)
      || site.start < 0 || site.end > source.length || site.start >= site.end
      || new TextDecoder().decode(source.slice(site.start, site.end)) !== condition
      || JSON.stringify(site.entered) !== JSON.stringify([true, enabled])
      || report.actions.exhaustive !== true || !decimal(report.actions.initialized_instances)
      || report.actions.initialized_instances === "0" || deliveries?.length !== 1
      || delivery.finding !== (enabled ? "changing" : "disabled")
      || !decimal(delivery.changing) || !decimal(delivery.named)
      || BigInt(delivery.changing) > BigInt(delivery.named)
      || (enabled ? delivery.changing === "0" : delivery.named !== "0")) {
    throw Error("The selected check differs from the guided coverage exercise.");
  }
  return report.scenario + " · " + report.property + "\nholds · " + report.states + " states explored\n"
    + (enabled ? "Quiescent was both false and true. The deliver action changed state."
      : "Quiescent was never true. Delivery was disabled. The convergence guarantee was never exercised.");
}
