//! Human explanations come from the shared catalog, never from parsing DSL text.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

#[cfg(target_arch = "wasm32")]
use crate::state::AppState;
#[cfg(target_arch = "wasm32")]
use leptos::prelude::*;

#[derive(Clone, Debug, serde::Deserialize)]
pub struct Guide {
    pub purpose: String,
    pub state: Vec<String>,
    pub actions: Vec<String>,
    pub assumptions: Vec<String>,
    pub scenarios: Vec<NamedExplanation>,
    pub properties: Vec<NamedExplanation>,
    pub outcomes: Outcomes,
    pub nonclaims: Vec<String>,
    pub references: Vec<Reference>,
}
#[derive(Clone, Debug, serde::Deserialize)]
pub struct NamedExplanation {
    pub name: String,
    pub explanation: String,
}
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Outcomes {
    pub exhausted: String,
    pub found: String,
    pub cutoff: String,
}
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Reference {
    pub title: String,
    pub url: String,
    pub context: String,
}

#[cfg(target_arch = "wasm32")]
pub fn selected_guide(state: &AppState) -> Option<Guide> {
    state
        .catalog
        .iter()
        .find(|e| e.id == state.example_id)?
        .guide
        .clone()
}

pub fn kind_explanation(kind: &str) -> &'static str {
    match kind {
        "invariant" => {
            "Invariant: ask whether a condition holds in every reachable state. One bad finite execution refutes it in this scope."
        }
        "temporal" => {
            "Temporal check: ask about every admitted execution over time. Fairness assumptions restrict schedules. A lasso is a finite prefix plus a loop that can repeat forever, demonstrating a progress failure."
        }
        "structural" => {
            "Configuration search: find fixed constants satisfying the model facts and this predicate. This is a static design question; it does not require a transition execution."
        }
        "reachable" => {
            "Reachability search: find one finite sequence of permitted transitions reaching a state with this predicate. Possible does not mean inevitable."
        }
        _ => {
            "The engine describes the selected query kind. Check the source declaration before interpreting its result."
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[component]
fn Paragraphs(items: Vec<String>) -> impl IntoView {
    view! { <ul>{items.into_iter().map(|text|view!{<li>{text}</li>}).collect_view()}</ul> }
}

#[cfg(target_arch = "wasm32")]
#[component]
pub(crate) fn ModelGuide(state: RwSignal<AppState>) -> impl IntoView {
    view! { <section class="model-guide" aria-labelledby="guide-heading">
        <h2 id="guide-heading">"Understand the model before running it"</h2>
        {move || {
            let s=state.get();
            let kind=s.properties().into_iter().find(|q|q.property==s.inputs.property).map(|q|q.kind).unwrap_or_default();
            let Some(guide)=selected_guide(&s) else {
                return view!{<p>"A model is a deliberately simplified description of a system. Constants select a fixed configuration; variables form its changing state. An action is one atomic permitted transition. Facts restrict the configurations admitted to the search."</p><p id="query-explanation">{kind_explanation(&kind)}</p>}.into_any();
            };
            let scenario=guide.scenarios.iter().find(|q|q.name==s.inputs.scenario).map(|q|q.explanation.clone()).unwrap_or_else(||"This scenario has no bundled guide. Read its source assumptions.".into());
            let property=guide.properties.iter().find(|q|q.name==s.inputs.property).map(|q|q.explanation.clone()).unwrap_or_else(||"This property has no bundled guide. Read its source declaration.".into());
            view!{
                <p class="guide-purpose">{guide.purpose}</p>
                <div class="selected-question"><h3>"Your selected question"</h3><p id="scenario-explanation"><strong>{format!("{}: ",s.inputs.scenario)}</strong>{scenario}</p><p id="property-explanation"><strong>{format!("{}: ",s.inputs.property)}</strong>{property}</p><p id="query-explanation" class="query-explanation">{kind_explanation(&kind)}</p></div>
                <div class="guide-sections">
                    <details><summary>"1. What is represented as state?"</summary><p>"Constants choose one configuration and stay fixed. Variables describe a state; actions move between states."</p><Paragraphs items=guide.state /></details>
                    <details><summary>"2. How can the system change?"</summary><p>"Each named action is an atomic transition. A witness lists the selected actions, their arguments and resulting states."</p><Paragraphs items=guide.actions /></details>
                    <details><summary>"3. Which assumptions bound the question?"</summary><Paragraphs items=guide.assumptions /></details>
                    <details><summary>"4. What would the evidence establish?"</summary><h4>"Completed search"</h4><p>{guide.outcomes.exhausted}</p><h4>"Found evidence"</h4><p>{guide.outcomes.found}</p><h4>"Budget cutoff"</h4><p>{guide.outcomes.cutoff}</p><p>"Saving a configuration preserves fixed choices. Pinning it asks the next question about that assignment, rather than searching all configurations again."</p></details>
                    <details><summary>"5. What is outside this model?"</summary><Paragraphs items=guide.nonclaims /></details>
                    <details><summary>"6. Where does the idea come from?"</summary><ul>{guide.references.into_iter().map(|reference|view!{<li><a href=reference.url target="_blank" rel="noopener noreferrer">{reference.title}</a><p>{reference.context}</p></li>}).collect_view()}</ul><p>"References give background and provenance. A small executable model is not a proof of the full system or of every claim in its source."</p></details>
                </div>
            }.into_any()
        }}
    </section> }
}

#[cfg(test)]
mod tests {
    use crate::state::Catalog;

    #[test]
    fn bundled_guides_have_complete_default_questions_and_public_references() {
        let catalog: Catalog =
            serde_json::from_str(include_str!("../../../examples/catalog.json")).unwrap();
        assert_eq!(catalog.examples.len(), 20);
        for example in catalog.examples {
            let guide = example.guide.expect("every bundled example has a guide");
            assert!(!guide.purpose.is_empty());
            for paragraphs in [
                &guide.state,
                &guide.actions,
                &guide.assumptions,
                &guide.nonclaims,
            ] {
                assert!(!paragraphs.is_empty());
                assert!(paragraphs.iter().all(|text| !text.trim().is_empty()));
            }
            assert!(guide.scenarios.iter().any(|s| s.name == example.scenario));
            assert!(guide.properties.iter().any(|p| p.name == example.property));
            assert!(!guide.references.is_empty());
            assert!(
                guide
                    .references
                    .iter()
                    .all(|r| r.url.starts_with("https://") && !r.context.is_empty())
            );
        }
    }
}
