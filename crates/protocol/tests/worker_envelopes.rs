use model_workbench_protocol::worker::{WorkerRequest, WorkerResponse};
use serde::de::DeserializeOwned;
use serde_json::Value;

fn fixtures() -> Value {
    serde_json::from_str(include_str!("fixtures/worker-envelopes.json")).unwrap()
}

fn verify_deserialization<T: DeserializeOwned>(cases: &Value) {
    for value in cases["valid"].as_array().unwrap() {
        assert!(
            serde_json::from_value::<T>(value.clone()).is_ok(),
            "{value}"
        );
    }
    for value in cases["invalid"].as_array().unwrap() {
        assert!(
            serde_json::from_value::<T>(value.clone()).is_err(),
            "{value}"
        );
    }
}

#[test]
fn worker_transport_shapes_keep_correlation_and_optional_digests() {
    let cases = fixtures();
    verify_deserialization::<WorkerRequest>(&cases["requests"]);
    verify_deserialization::<WorkerResponse>(&cases["responses"]);
    let results = cases["responses"]["valid"].as_array().unwrap();
    let absent: WorkerResponse = serde_json::from_value(results[2].clone()).unwrap();
    let null: WorkerResponse = serde_json::from_value(results[3].clone()).unwrap();
    assert_eq!(absent, null);
    assert_eq!(serde_json::to_value(absent).unwrap(), results[2]);
}
