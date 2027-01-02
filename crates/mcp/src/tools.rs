// SPDX-License-Identifier: MPL-2.0

use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};

use crate::{Workbench, batch, tool_error};
use model_workbench_protocol::{
    tools::{
        batch::CheckAllToolArguments, batch::CompareScenariosToolArguments,
        bundle::ResolveBundleToolArguments, continuation::ContinuationCheckToolArguments,
        continuation::ContinuationChoicesToolArguments, contrast::ContrastToolArguments,
        describe::DescribeToolArguments, fairness::CompareFairnessToolArguments,
        fairness::InspectFairnessToolArguments, fairness::RelaxFairnessToolArguments,
        observation::ObservationTool, observation::ObservationToolArguments,
        ordinary_check::OrdinaryCheckToolArguments, recording::CheckRecordingToolArguments,
        recording::RecordingContinuationToolArguments, recording::RecordingResponseToolArguments,
        reduction::CheckReducedSafetyToolArguments, reduction::InspectReductionToolArguments,
        replay::ReplayDiagramToolArguments, replay::ReplayToolArguments,
        replay::ShortenLoopToolArguments, verified_check::VerifiedCheckToolArguments,
    },
    wire::bundle::{BundleArguments, BundleRequest},
};

#[tool_router(vis = "pub(super)")]
impl Workbench {
    #[tool(
        description = "List state variables and declared scenario and property pairs for a supplied finite model. Does not check the design or validate all expressions.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_describe(
        &self,
        Parameters(input): Parameters<DescribeToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check one supplied model and exact declared pair with ordinary exhaustive checking. A cutoff is inconclusive. Set include_trace to pass trace unchanged to replay or replay_diagram. Set include_instance to pin the selected configuration. Retry without artifacts on output_limit.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check(
        &self,
        Parameters(input): Parameters<OrdinaryCheckToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Compare two scenarios for one property. Supply baseline_trace to replay a specific failure instead of searching for one. Optional state selects a baseline position. Use observables in behavior mode to track variable differences before a blocked call. Inspect assessment for the baseline path and alternative.result for the independent verdict. Blocking one path does not establish safety. Includes replayable trace text when available.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_contrast(
        &self,
        Parameters(input): Parameters<ContrastToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Strictly replay a trace against its original model. A valid replay confirms this execution only. Use explain_fairness with an optional separate guard_work_limit to diagnose disabling steps. Incomplete diagnoses do not change replay validity.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_replay(
        &self,
        Parameters(input): Parameters<ReplayToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Strictly replay a supplied trace and return Mermaid sequence diagram text. A diagram describes this execution only. Keep the original trace for replay.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_replay_diagram(
        &self,
        Parameters(input): Parameters<ReplayDiagramToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check a state invariant and measure branch and action activity in one labeled search. A passing implication can be unexercised. Only exhaustive observations establish absence. A cutoff leaves the check unresolved.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_invariant_coverage(
        &self,
        Parameters(input): Parameters<ObservationToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request(ObservationTool::InvariantCoverage))
            .await
    }

    #[tool(
        description = "For a single temporal response clause, count named edges and those taken while a response was due. Pending and discharging counts are per obligation. Only exhaustive reports establish absence. This does not establish fairness.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_pending_coverage(
        &self,
        Parameters(input): Parameters<ObservationToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request(ObservationTool::PendingCoverage))
            .await
    }

    #[tool(
        description = "Check one supplied scenario and property with explicit solver selection. Prefer auto. Inspect report.result.verdict, solver and evidence. A cutoff is inconclusive. Optionally supply an instance to restrict the claim to one configuration. Replay report.trace separately.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check_verified(
        &self,
        Parameters(input): Parameters<VerifiedCheckToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Replay a temporal failure prefix and list concrete next steps. Supply report.trace and report.instance_artifact from check_verified. Truncated and cutoff lists do not establish absence. Choices alone cannot establish fairness.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_continuation_choices(
        &self,
        Parameters(input): Parameters<ContinuationChoicesToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check one exact next step after a temporal failure prefix. Inspect report.outcome for this obligation only. Replay report.failure_trace for fair_failure. A cutoff is inconclusive.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_continuation_check(
        &self,
        Parameters(input): Parameters<ContinuationCheckToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "List the weak and strong fairness obligations of one declared temporal query. Include a pinned instance if constants are free. Groups show the declaring scenario, source byte span and obligation indices. Inspection checks no executions and gives no progress verdict.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_inspect_fairness(
        &self,
        Parameters(input): Parameters<InspectFairnessToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Plan reduced safety checking without visiting states. Ready means eligible, never a verdict. Inspect report.decision for retained and omitted variables, a decline reason, or a cutoff phase. Optionally supply a dependency analysis cap within work_limit and one class per enum sort, at most 16 adjacent swaps total.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_inspect_reduction(
        &self,
        Parameters(input): Parameters<InspectReductionToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check an invariant by certified reduction. Returns holds, violation or cutoff. Counts are representatives and generated named edges. Replay report.trace unchanged when present. Optional classes and analysis cap follow inspect_reduction.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check_reduced_safety(
        &self,
        Parameters(input): Parameters<CheckReducedSafetyToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Inspect possible typed reads and upstream action dependencies. For behavioral state and action checks inspect report.influence. Static dependencies do not prove reachability or causality. Unknown or cutoff leaves gaps.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_inspect_property(
        &self,
        Parameters(input): Parameters<ObservationToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request(ObservationTool::InspectProperty))
            .await
    }

    #[tool(
        description = "Replay one matched model path and observe a response property. Null responded_at means pending at the end of the observed prefix. A cutoff leaves gaps. This does not validate the recording mapping or prove eventual progress.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_recording_response(
        &self,
        Parameters(input): Parameters<RecordingResponseToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Explore fair futures of one modeled response trigger. Replay report.outcome.trace for fair_failure. This says nothing about unrecorded implementation behavior. A cutoff is inconclusive.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_recording_continuation(
        &self,
        Parameters(input): Parameters<RecordingContinuationToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Compare recorded commands, replies and observed fields with one supplied model and mapping. Matched explains this run only. Mismatch identifies the first incompatible prefix. Unresolved is inconclusive. Pass JSON.stringify(report) from a match to recording_response.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check_recording(
        &self,
        Parameters(input): Parameters<CheckRecordingToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Check one property independently in 2 to 32 distinct scenarios in the supplied order. First is baseline. Each row has the check_verified result and changes listing scope and binding names relative to baseline, or null if unavailable. Compare report.result.selection for values. A missing binding is free. No causal claim. Checked includes violations. Cutoffs or diagnostics mean incomplete. At most 5000000 requested work across all rows. Use contrast to investigate a specific path.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_compare_scenarios(
        &self,
        Parameters(input): Parameters<CompareScenariosToolArguments>,
    ) -> CallToolResult {
        self.run(move || batch::compare_scenarios(&input)).await
    }

    #[tool(
        description = "Run 1 to 32 declared checks in source order, optionally intersecting scenarios and properties lists. Every name must match. Review selection.missing_combinations for undeclared pairs. Use the same solver and a work_limit per query. At most 5000000 total requested work. Prefer auto. Inspect each row's status and report.result.verdict. Checked includes violations. Incomplete means a per-check diagnostic or cutoff occurred. Declaration errors return diagnostic without rows. Replay individual traces separately.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_check_all(
        &self,
        Parameters(input): Parameters<CheckAllToolArguments>,
    ) -> CallToolResult {
        self.run(move || batch::check_all(&input)).await
    }

    #[tool(
        description = "Remove exact copies of a repeated temporal loop under a shared work limit. Only shortened returns a replacement trace, after independent strict replay. Unchanged does not establish global minimality. Cutoff names the interrupted phase.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_shorten_loop(
        &self,
        Parameters(input): Parameters<ShortenLoopToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Test each labeled scheduling assumption independently against the same baseline. Weaken strong rules and drop each rule. Inspection has a separate 5000000 work allowance. Checks and strict replay share work_limit. Compared may include violations. Inspect report.relaxation for replay status and trace digests. For evidence_row use report.selected_evidence.artifact. Replay a pair with its source and trace. Retry without evidence_row on output_limit. No combinations are tested.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_relax_fairness(
        &self,
        Parameters(input): Parameters<RelaxFairnessToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Compare one temporal property across ordered scenarios sharing a scope and configuration. The shared allowance pays for checks first, then replay. Inspect report.comparison.summary for separate comparison and evidence completion. Compared can include violations. The first listed hold does not establish minimality. Check trigger coverage.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_compare_fairness(
        &self,
        Parameters(input): Parameters<CompareFairnessToolArguments>,
    ) -> CallToolResult {
        self.execute(input.engine_request()).await
    }

    #[tool(
        description = "Resolve a model from an explicit source bundle. No paths or URLs are fetched. Pass report.source unchanged to check_verified and replay. Resolution alone establishes no verdict.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn model_workbench_resolve_bundle(
        &self,
        Parameters(input): Parameters<ResolveBundleToolArguments>,
    ) -> CallToolResult {
        let Ok(bundle) = serde_json::from_str(input.bundle_text()) else {
            return tool_error("Invalid source bundle.");
        };
        self.execute(BundleRequest::ResolveBundle(BundleArguments {
            entry: input.entry().into(),
            bundle,
        }))
        .await
    }
}
