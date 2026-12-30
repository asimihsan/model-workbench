# A paused writer

A worker resumes after another worker gets the lease. Your team needs
to decide when it can safely tell the new worker that older writes will
be refused.

Predict what the storage service needs to do. Then use the
[Fencing exercise](https://modelworkbench.dev/releases/RELEASE_SHA/docs/fencing/) to test
your prediction. Choose one result that challenges a design claim.
Identify the two adjacent states that matter and describe what changed.

Suppose the storage process now restarts immediately after it replies.
Would you keep your recommendation? Explain what evidence you would
bring to a review and what the model leaves open.
