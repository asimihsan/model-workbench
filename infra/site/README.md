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
runs `mise run infra:site-check`, which also tests routing and validates both
DNS configurations in a temporary directory. To provision:

```sh
npm run synth
AWS_PROFILE=retail tofu init
AWS_PROFILE=retail tofu plan -out=site.tfplan
AWS_PROFILE=retail tofu apply site.tfplan
```

This first configuration requests the ACM certificate and creates CloudFront
on its distribution hostname. Seed and check the first release there. Then
repeat the plan and apply after synthesizing with
`MODELWORKBENCH_PUBLIC_DNS=true npm run synth`. Use that setting on subsequent
production runs to retain the public aliases.
