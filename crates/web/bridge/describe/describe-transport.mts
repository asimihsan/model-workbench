import type {DescribeRequest} from "./describe-request.mjs";
import type {DescribeReply} from "./describe-reply.mjs";
import {presentationFlags} from "./describe-policy.mjs";
import isDescribe from "./validate-describe-request.mjs";
import isReply from "./validate-describe-reply.mjs";
import {parseWireJson} from "./parse-wire-json.mjs";

type Report = Extract<DescribeReply, {ok: true}>["report"];
type Failure = Extract<DescribeReply, {ok: false}>["error"];
type Query = Report["description"]["queries"][number];

interface Engine {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
  matches_action_locations(source: string, inventory: string): boolean;
}

interface Declared {
  status: "declared";
  model: string;
  queries: Query[];
  variables: string[];
  selection?: NonNullable<DescribeRequest["filters"]> & {
    indices: number[];
    missing_combinations: string;
  };
  reduction_choices?: NonNullable<Report["reduction_choices"]>;
  fairness_groups?: NonNullable<Report["fairness_groups"]>;
  locations?: NonNullable<Report["locations"]>;
}

type Result = Declared | {status: "output_limit"} |
  (Pick<Failure, "kind" | "span" | "message"> & {status: "diagnostic"; truncated: boolean});

const encoder = new TextEncoder();

function select(request: DescribeRequest, queries: Query[], selection: Report["selection"]):
  Declared["selection"] {
  const {scenarios = [], properties = []} = request.filters ?? {};
  if (!scenarios.length && !properties.length) {
    if (selection) throw Error("Unexpected declaration selection");
    return undefined;
  }
  const indices: number[] = [];
  const seenScenarios = new Set<string>();
  const seenProperties = new Set<string>();
  for (const [index, query] of queries.entries()) {
    if (scenarios.length && !scenarios.includes(query.scenario)) continue;
    if (properties.length && !properties.includes(query.property)) continue;
    indices.push(index);
    seenScenarios.add(query.scenario);
    seenProperties.add(query.property);
  }
  const missing = String(Math.max(0, scenarios.length * properties.length - indices.length));
  if (scenarios.some(name => !seenScenarios.has(name)) || properties.some(name => !seenProperties.has(name)) ||
      !selection || selection.indices.length !== indices.length ||
      selection.indices.some((value, i) => value !== indices[i]) ||
      selection.missing_combinations !== missing) throw Error("Invalid declaration selection");
  return {scenarios, properties, indices, missing_combinations: missing};
}

function summarize(engine: Engine, request: DescribeRequest, report: Report, sourceHash: string): Result {
  const {model, queries} = report.description;
  const {variables, reduction_choices, fairness_groups, locations} = report;
  if (!variables || variables.some(name => !name.length) || new Set(variables).size !== variables.length) {
    throw Error("Invalid state variable inventory");
  }
  const selection = select(request, queries, report.selection);
  const declared: Declared = {status: "declared", model, queries, variables};
  if (selection) {
    declared.queries = selection.indices.map(index => {
      const query = queries[index];
      if (!query) throw Error("Missing selected query");
      return query;
    });
    declared.selection = selection;
  }
  if (request.include_reduction_choices) {
    if (!reduction_choices || Object.entries(reduction_choices).some(([sort, members]) =>
      !sort || members.length < 2 || members.some(member => !member.length) ||
      new Set(members).size !== members.length)) throw Error("Invalid reduction choices");
    declared.reduction_choices = reduction_choices;
  }
  if (request.include_fairness_groups) {
    if (!fairness_groups || fairness_groups.length !== queries.length ||
        fairness_groups.some((id, i) => id !== null && (queries[i]?.kind !== "temporal" || id > i))) {
      throw Error("Invalid fairness groups");
    }
    declared.fairness_groups = fairness_groups;
  }
  if (request.include_action_locations) {
    const inventory = JSON.stringify(locations);
    if (encoder.encode(inventory).length > 65536) return {status: "output_limit"};
    if (!locations || locations.source_sha256 !== sourceHash ||
        !engine.matches_action_locations(request.source, inventory)) throw Error("Invalid action locations");
    declared.locations = locations;
  }
  return declared;
}

type Digest = (raw: string) => Promise<string>;

export async function describeReply(engine: Engine, request: DescribeRequest,
  digest: Digest): Promise<DescribeReply> {
  if (!isDescribe(request)) throw Error("Invalid describe request");
  const raw = engine.execute(JSON.stringify(request));
  const reply = parseWireJson(raw);
  if (!isReply(reply)) throw Error("Invalid describe reply");
  if (reply.ok && presentationFlags.some(flag => request[flag]) &&
      engine.presentation_sha256() !== await digest(raw)) throw Error("Describe reply changed in transit");
  if (reply.ok && Object.values(reply.report).some(value => value === null)) {
    throw Error("Invalid Describe report fields");
  }
  return reply;
}

export async function describe(engine: Engine, request: DescribeRequest, sourceHash: string,
  digest: Digest): Promise<Result> {
  const reply = await describeReply(engine, request, digest);
  if (!reply.ok) {
    const {kind, message, span} = reply.error;
    return {status: "diagnostic", kind, span, message: message.slice(0, 1024), truncated: message.length > 1024};
  }
  return summarize(engine, request, reply.report, sourceHash);
}
