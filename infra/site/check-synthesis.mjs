import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { argv, stdout } from "node:process";

const mode = argv[2];
assert.ok(mode === "bootstrap" || mode === "public", "Expected bootstrap or public DNS mode");
const config = JSON.parse(readFileSync("cdk.tf.json", "utf8"));
const { data, resource } = config;
const distribution = resource.aws_cloudfront_distribution.distribution;
const domains = mode === "public" ? ["modelworkbench.dev", "www.modelworkbench.dev"] : [];
assert.deepEqual([...(distribution.aliases ?? [])].sort(), domains, "CloudFront custom domains");
assert.equal(distribution.is_ipv6_enabled, true, "CloudFront IPv6");
if (mode === "public") {
  assert.equal(distribution.viewer_certificate.acm_certificate_arn,
    "${aws_acm_certificate_validation.validation.certificate_arn}", "CloudFront must wait for ACM validation");
} else {
  assert.equal(distribution.viewer_certificate.cloudfront_default_certificate, true);
}

const aliases = Object.values(resource.aws_route53_record).filter((record) => record.alias);
assert.deepEqual(
  aliases.map(({ name, type }) => `${name} ${type}`).sort(),
  domains.flatMap((domain) => [`${domain} A`, `${domain} AAAA`]),
  "Exactly one A and AAAA alias per public domain",
);
for (const record of aliases) {
  assert.equal(record.zone_id, "${data.aws_route53_zone.zone.zone_id}");
  assert.deepEqual(record.alias, {
    name: "${aws_cloudfront_distribution.distribution.domain_name}",
    zone_id: "${aws_cloudfront_distribution.distribution.hosted_zone_id}",
    evaluate_target_health: false,
  });
}
assert.deepEqual(distribution.origin, [{
  domain_name: "${aws_s3_bucket.site.bucket_regional_domain_name}",
  origin_access_control_id: "${aws_cloudfront_origin_access_control.origin.id}",
  origin_id: "site",
}], "CloudFront must use the private S3 REST origin through OAC");
assert.equal(resource.aws_cloudfront_origin_access_control.origin.signing_behavior, "always");
const access = resource.aws_s3_bucket_public_access_block.private;
assert.equal(access.bucket, "${aws_s3_bucket.site.id}");
for (const flag of ["block_public_acls", "block_public_policy", "ignore_public_acls", "restrict_public_buckets"]) {
  assert.equal(access[flag], true, flag);
}

const endpoint = data.aws_vpc_endpoint.runner_s3;
assert.deepEqual(
  Object.fromEntries(Object.entries(endpoint).filter(([field]) => field !== "//")),
  {
    region: "us-east-2",
    service_name: "com.amazonaws.us-east-2.s3",
    state: "available",
    vpc_endpoint_type: "Gateway",
    vpc_id: "vpc-bac504d3",
  },
  "Resolve the available S3 gateway in the runner VPC",
);

const releases = ["${aws_s3_bucket.site.arn}/releases/*"];
assert.equal(resource.aws_iam_user_policy.publisher_policy.user, "${aws_iam_user.publisher.name}");
assert.equal(resource.aws_iam_user_policy.publisher_policy.policy,
  "${data.aws_iam_policy_document.publisher_access.json}");
assert.deepEqual(new Set(data.aws_iam_policy_document.publisher_access.statement), new Set([
  {
    effect: "Allow",
    actions: ["s3:GetObject", "s3:PutObject"],
    resources: releases,
    condition: [{ test: "StringEquals", variable: "aws:SourceVpce", values: ["${data.aws_vpc_endpoint.runner_s3.id}"] }],
  },
  {
    effect: "Allow",
    actions: ["cloudfront-keyvaluestore:DescribeKeyValueStore", "cloudfront-keyvaluestore:GetKey", "cloudfront-keyvaluestore:PutKey"],
    resources: ["${aws_cloudfront_key_value_store.releases.arn}"],
  },
]), "Publisher may upload from the runner endpoint and promote this site's releases");

assert.equal(resource.aws_s3_bucket_policy.origin_policy.bucket, "${aws_s3_bucket.site.id}");
assert.equal(resource.aws_s3_bucket_policy.origin_policy.policy, "${data.aws_iam_policy_document.origin_access.json}");
assert.deepEqual(new Set(data.aws_iam_policy_document.origin_access.statement), new Set([
  {
    effect: "Allow",
    principals: [{ type: "Service", identifiers: ["cloudfront.amazonaws.com"] }],
    actions: ["s3:GetObject"],
    resources: releases,
    condition: [{ test: "StringEquals", variable: "AWS:SourceArn", values: ["${aws_cloudfront_distribution.distribution.arn}"] }],
  },
  {
    effect: "Deny",
    principals: [{ type: "AWS", identifiers: ["${aws_iam_user.publisher.arn}"] }],
    actions: ["s3:PutObject"],
    resources: releases,
    condition: [{ test: "StringNotEquals", variable: "s3:if-none-match", values: ["*"] }],
  },
]), "Only the site distribution can read through OAC and the publisher cannot overwrite releases");
stdout.write(`Verified synthesized site configuration for ${mode} DNS\n`);
