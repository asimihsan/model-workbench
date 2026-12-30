use super::{Request, json, publication, render_report};
use crate::{check::versioned, output_error, result_json};
use model_workbench::{
    ContrastStatus, Diagnostic, DistinguishingOptions, ScheduleFinding, SchedulePhase,
    find_distinguishing_schedule,
};
use model_workbench_protocol::{
    WorkUnits,
    contrast::distinguish::{Finding, Phase, Progress, Report, Schema},
};
use std::{borrow::Cow, io::Write};

pub(super) fn run(
    out: &mut impl Write,
    request: &Request,
    limits: DistinguishingOptions,
) -> Result<u8, Diagnostic> {
    let mut source = None;
    let result = result_json::source(&request.model, Some(&mut source)).and_then(|doc| {
        find_distinguishing_schedule(
            &doc,
            &request.property,
            &request.baseline,
            &request.alternative,
            limits,
        )
    });
    let verified = match &result {
        Ok(r) => match &r.finding {
            ScheduleFinding::Distinguished(v) => Some(v.as_ref()),
            _ => None,
        },
        _ => None,
    };
    let publication = publication::save(request.trace_dir.as_deref(), verified);
    if request.json {
        let progress = result.as_ref().ok().map(|r| Progress {
            pairs: WorkUnits(r.pairs as u64),
            retained_values: WorkUnits(r.retained_values as u64),
            edges: WorkUnits(r.edges),
            shared_failures: WorkUnits(r.shared_failures),
            search_work: WorkUnits(r.search_work),
            verification_charge: WorkUnits(r.verification_charge),
        });
        let finding = match &result {
            Err(e) => Finding::Error {
                diagnostic: versioned::diagnostic(e),
            },
            Ok(r) => match &r.finding {
                ScheduleFinding::Exhausted => Finding::Exhausted {},
                ScheduleFinding::Cutoff(p) => Finding::Cutoff {
                    phase: match p {
                        SchedulePhase::Initialization => Phase::Initialization,
                        SchedulePhase::Expansion => Phase::Expansion,
                        SchedulePhase::Retention => Phase::Retention,
                        SchedulePhase::Evidence => Phase::Evidence,
                        SchedulePhase::Verification => Phase::Verification,
                    },
                },
                ScheduleFinding::Distinguished(v) => Finding::Distinguished {
                    witness: Cow::Borrowed(
                        &v.baseline
                            .trace
                            .as_ref()
                            .expect("verified schedule")
                            .replay()
                            .witness,
                    ),
                    verification: Box::new(json::typed(
                        request,
                        source.clone(),
                        None,
                        None,
                        Ok(v),
                        &publication,
                        None,
                    )),
                },
            },
        };
        let document = Report {
            schema: Schema::V1,
            engine: versioned::engine(),
            source_sha256: source.map(Cow::Owned),
            property: request.property.as_str().into(),
            baseline: request.baseline.as_str().into(),
            alternative: request.alternative.as_str().into(),
            work_limit: WorkUnits(limits.work_limit),
            pair_limit: WorkUnits(limits.pair_limit as u64),
            value_limit: WorkUnits(limits.value_limit as u64),
            progress,
            result: finding,
        };
        serde_json::to_writer(&mut *out, &document).map_err(|e| output_error(e.into()))?;
        writeln!(out).map_err(output_error)?;
    } else if let Ok(r) = &result {
        writeln!(
            out,
            "First failure of {} in {} compared with {}",
            r.property, r.baseline, r.alternative
        )
        .map_err(output_error)?;
        writeln!(
            out,
            "pairs={} edges={} shared_failures={} retained_values={} search_work={} verification_charge={} work_limit={} pair_limit={} value_limit={}",
            r.pairs, r.edges, r.shared_failures, r.retained_values, r.search_work,
            r.verification_charge, limits.work_limit, limits.pair_limit, limits.value_limit,
        )
        .map_err(output_error)?;
        match &r.finding{
        ScheduleFinding::Exhausted=>writeln!(out,"No distinguishing schedule exists from the shared start. Both policies can still share failures."),
        ScheduleFinding::Cutoff(p)=>writeln!(out,"Inconclusive during {p:?}."),
        ScheduleFinding::Distinguished(v)=>{
            writeln!(out,"Shortest distinguishing schedule found. Check the independent alternative verdict before treating this as a repair.").map_err(output_error)?;
            render_report(out,v).map_err(output_error)?;
            publication.render(out)
        }
    }.map_err(output_error)?;
    }
    if let Some(error) = publication.error() {
        return Err(error);
    }
    match result?.finding {
        ScheduleFinding::Cutoff(_) => Ok(3),
        ScheduleFinding::Exhausted => Ok(0),
        ScheduleFinding::Distinguished(v) => match v.status {
            ContrastStatus::Complete => Ok(0),
            ContrastStatus::Cutoff(_) => Ok(3),
            ContrastStatus::Error(error) => Err(error),
        },
    }
}
