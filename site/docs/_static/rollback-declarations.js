const identifier = /^[A-Za-z_][A-Za-z_0-9]{0,127}$/;
const maxQueries = 512;

export function declaredChoices(report) {
  const queries = report?.description?.queries;
  if (report?.kind !== "description" || !Array.isArray(queries) || queries.length > maxQueries) return;
  const choices = new Map();
  for (const query of queries) {
    const {scenario, property} = query ?? {};
    if (typeof scenario !== "string" || typeof property !== "string"
        || !identifier.test(scenario) || !identifier.test(property)) return;
    if (!choices.has(scenario)) choices.set(scenario, new Set());
    choices.get(scenario).add(property);
  }
  return choices;
}

export function attachDeclarationPicker(byId, settings, currentSource) {
  const status = byId("workspace-declaration-status");
  const scenarioList = byId("workspace-scenarios");
  const propertyList = byId("workspace-properties");
  const alternativeList = byId("workspace-alternatives");
  let choices, describedSource, comparedTrace;
  const replace = (list, labels) => {
    list.replaceChildren(...Array.from(labels, label => new Option(label, label)));
  };
  function clear() {
    choices = describedSource = comparedTrace = undefined;
    status.textContent = "";
    replace(scenarioList, []);
    replace(propertyList, []);
    replace(alternativeList, []);
  }
  function update(trace) {
    if (!choices) return;
    if (describedSource !== currentSource()) return clear();
    replace(scenarioList, choices.keys());
    replace(propertyList, choices.get(settings.scenario.value) ?? []);
    const alternatives = trace ? [...choices].filter(([scenario, properties]) =>
      scenario !== trace.selection.scenario && properties.has(trace.selection.property))
      .map(([scenario]) => scenario) : [];
    replace(alternativeList, alternatives);
    if (trace && trace !== comparedTrace && !alternatives.includes(settings.alternative.value)) {
      settings.alternative.value = alternatives[0] ?? "";
    }
    comparedTrace = trace;
  }
  function show(response, request) {
    if (request.source !== currentSource()) return;
    clear();
    if (!response.ok) {
      status.textContent = response.error.message;
      return;
    }
    choices = declaredChoices(response.report);
    if (!choices?.size) {
      status.textContent = "No suggestions available. Enter a scenario and property from the model.";
      return;
    }
    describedSource = request.source;
    if (!choices.get(settings.scenario.value)?.has(settings.property.value)) {
      const scenario = choices.has(settings.scenario.value)
        ? settings.scenario.value : choices.keys().next().value;
      settings.scenario.value = scenario;
      settings.property.value = choices.get(scenario).values().next().value;
    }
    status.textContent = "Loaded declared checks. Choose a scenario and property or enter their names.";
  }
  return {status, clear, update, show};
}
