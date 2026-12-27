# Model Workbench hosting

CDK Terrain synthesizes the site infrastructure for OpenTofu. Use the
`retail` IAM Identity Center profile for infrastructure changes. Site releases
use a separate Forgejo publisher identity.

The Route 53 registration owns the public zone for `modelworkbench.dev`.
The backend uses the versioned, encrypted, private S3 bucket
`modelworkbench-state-519160639284` with native S3 locking. Administrator access
is needed to bootstrap that bucket in `us-east-2` before running `tofu init`.

From this directory, install the locked Node dependencies with `npm ci`, then
run `npm run check` to run strict TypeScript and type-aware ESLint. Forgejo
runs `mise run infra:site-check`, which tests routing, asserts the synthesized
aliases and access policies, and validates both DNS modes in a temporary
directory. To provision:

```sh
MODELWORKBENCH_PUBLIC_DNS=false npm run synth
AWS_PROFILE=retail tofu init
AWS_PROFILE=retail tofu plan -out=site.tfplan
AWS_PROFILE=retail tofu apply site.tfplan
```

This first configuration requests the ACM certificate and creates CloudFront
on its distribution hostname. Seed and check the first release there. Then
repeat the plan and apply after synthesizing with
`MODELWORKBENCH_PUBLIC_DNS=true npm run synth`. Use that setting on subsequent
production runs to retain the apex and `www` aliases. Synthesis requires an
explicit DNS setting. CloudFront redirects
`www.modelworkbench.dev` to the apex.

The Forgejo publisher takes the browser-tested artifact from the same run,
checks every SHA-256 entry in `build.json`, uploads immutable S3 objects, then
uses the release store ETag to switch `current`. The
`MODELWORKBENCH_SITE_PUBLISHER` repository secret contains the publisher access
key, its secret, the release store ARN, and the distribution hostname. Manage
the access key separately from OpenTofu state.

S3 accepts publisher writes through the runner gateway endpoint and requires
conditional creation. OpenTofu resolves the available S3 gateway in the
Forgejo runner VPC during planning and uses its ID in the publisher policy.
The lookup fails if there is no unique match.

The CloudFront KeyValueStore write permission is scoped to the site store and
can be exercised wherever the credential is usable.

To roll back during an incident, verify the older release at
`/releases/<revision>/`, then use the store’s current ETag to replace its
`current` value with that revision. Keep the older release objects in S3.
