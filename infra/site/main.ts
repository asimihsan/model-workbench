import { App, TerraformStack, S3Backend, TerraformOutput, Fn, Token, TerraformIterator } from "cdktn";
import { AwsProvider } from "@cdktn/provider-aws/lib/provider";
import { S3Bucket } from "@cdktn/provider-aws/lib/s3-bucket";
import { S3BucketPublicAccessBlock } from "@cdktn/provider-aws/lib/s3-bucket-public-access-block";
import { S3BucketPolicy } from "@cdktn/provider-aws/lib/s3-bucket-policy";
import { CloudfrontOriginAccessControl } from "@cdktn/provider-aws/lib/cloudfront-origin-access-control";
import { CloudfrontDistribution } from "@cdktn/provider-aws/lib/cloudfront-distribution";
import { CloudfrontFunction } from "@cdktn/provider-aws/lib/cloudfront-function";
import { CloudfrontKeyValueStore } from "@cdktn/provider-aws/lib/cloudfront-key-value-store";
import { AcmCertificate } from "@cdktn/provider-aws/lib/acm-certificate";
import { AcmCertificateValidation } from "@cdktn/provider-aws/lib/acm-certificate-validation";
import { Route53Record } from "@cdktn/provider-aws/lib/route53-record";
import { DataAwsRoute53Zone } from "@cdktn/provider-aws/lib/data-aws-route53-zone";
import { DataAwsVpcEndpoint } from "@cdktn/provider-aws/lib/data-aws-vpc-endpoint";
import { DataAwsIamPolicyDocument } from "@cdktn/provider-aws/lib/data-aws-iam-policy-document";
import { IamUser } from "@cdktn/provider-aws/lib/iam-user";
import { IamUserPolicy } from "@cdktn/provider-aws/lib/iam-user-policy";
import { copyFileSync, readFileSync } from "node:fs";

const domain = "modelworkbench.dev";
const www = `www.${domain}`;
const account = "519160639284";
const region = "us-east-2";
const bucketName = `modelworkbench-site-${account}`;
// The runner fleet VPC is provisioned by self-hosted-forgejo.
const runnerVpc = "vpc-bac504d3";
const dnsSetting = process.env.MODELWORKBENCH_PUBLIC_DNS;
if (dnsSetting !== "true" && dnsSetting !== "false") {
  throw new Error("Set MODELWORKBENCH_PUBLIC_DNS explicitly to true or false");
}
const publicDns = dnsSetting === "true";
const app = new App({
  outdir: ".build/terraform",
  context: { targetVersions: { opentofu: ">=1.10.0 <2" } },
});
const stack = new TerraformStack(app, "site");
new S3Backend(stack, {
  bucket: `modelworkbench-state-${account}`,
  key: "site/terraform.tfstate",
  region,
  encrypt: true,
  useLockfile: true,
});
new AwsProvider(stack, "aws", { region, allowedAccountIds: [account] });
const virginia = new AwsProvider(stack, "virginia", {
  alias: "virginia", region: "us-east-1", allowedAccountIds: [account],
});
const bucket = new S3Bucket(stack, "site", { bucket: bucketName, lifecycle: { preventDestroy: true } });
const privateBucket = new S3BucketPublicAccessBlock(stack, "private", {
  bucket: bucket.id, blockPublicAcls: true, blockPublicPolicy: true,
  ignorePublicAcls: true, restrictPublicBuckets: true,
});
const oac = new CloudfrontOriginAccessControl(stack, "origin", {
  name: "modelworkbench", originAccessControlOriginType: "s3",
  signingBehavior: "always", signingProtocol: "sigv4",
});
const store = new CloudfrontKeyValueStore(stack, "releases", { name: "modelworkbench-releases" });
const router = new CloudfrontFunction(stack, "router", {
  name: "modelworkbench-route", runtime: "cloudfront-js-2.0", publish: true,
  code: readFileSync("viewer-request.js", "utf8"),
  keyValueStoreAssociations: [store.arn],
});
const zone = new DataAwsRoute53Zone(stack, "zone", { name: domain, privateZone: false });
const cert = new AcmCertificate(stack, "certificate", {
  provider: virginia, domainName: domain, validationMethod: "DNS",
  subjectAlternativeNames: publicDns ? [www] : [],
  lifecycle: { createBeforeDestroy: true },
});
const certificateOptions = TerraformIterator.fromComplexList(cert.domainValidationOptions, "domain_name");

function certificateRecord(hostname: string, field: "resource_record_name" | "resource_record_value"): string {
  const recordsByDomain = certificateOptions.forExpressionForMap(
    certificateOptions.getString("domain_name"),
    certificateOptions.getString(field),
  );
  return Token.asString(Fn.lookup(recordsByDomain, hostname));
}

function validationRecord(id: string, hostname: string): Route53Record {
  return new Route53Record(stack, id, {
    zoneId: zone.zoneId,
    name: certificateRecord(hostname, "resource_record_name"),
    type: "CNAME", ttl: 60,
    records: [certificateRecord(hostname, "resource_record_value")],
  });
}

const validation = validationRecord("validation_record", domain);
const validations = [validation.fqdn];
if (publicDns) {
  validations.push(validationRecord("www_validation_record", www).fqdn);
}
const certificate = new AcmCertificateValidation(stack, "validation", {
  provider: virginia, certificateArn: cert.arn, validationRecordFqdns: validations,
});
const distribution = new CloudfrontDistribution(stack, "distribution", {
  enabled: true, isIpv6Enabled: true, priceClass: "PriceClass_100",
  aliases: publicDns ? [domain, www] : [],
  origin: [{
    originId: "site", domainName: bucket.bucketRegionalDomainName, originAccessControlId: oac.id,
  }],
  defaultCacheBehavior: {
    targetOriginId: "site", viewerProtocolPolicy: "redirect-to-https",
    allowedMethods: ["GET", "HEAD"], cachedMethods: ["GET", "HEAD"], compress: true,
    cachePolicyId: "658327ea-f89d-4fab-a63d-7e88639e58f6",
    functionAssociation: [{ eventType: "viewer-request", functionArn: router.arn }],
  },
  restrictions: { geoRestriction: { restrictionType: "none" } },
  viewerCertificate: publicDns ? {
    acmCertificateArn: certificate.certificateArn, sslSupportMethod: "sni-only",
    minimumProtocolVersion: "TLSv1.2_2021",
  } : { cloudfrontDefaultCertificate: true },
});
if (publicDns) {
  for (const [id, name] of [["apex", domain], ["www", www]] as const) {
    for (const type of ["A", "AAAA"]) {
      new Route53Record(stack, id === "apex" ? `alias_${type}` : `www_alias_${type}`, {
        zoneId: zone.zoneId, name, type,
        alias: { name: distribution.domainName, zoneId: distribution.hostedZoneId, evaluateTargetHealth: false },
      });
    }
  }
}

const endpoint = new DataAwsVpcEndpoint(stack, "runner_s3", {
  region, vpcId: runnerVpc, serviceName: `com.amazonaws.${region}.s3`,
  vpcEndpointType: "Gateway", state: "available",
});
const user = new IamUser(stack, "publisher", { name: "modelworkbench-site-publisher" });
const objects = `${bucket.arn}/releases/*`;
const key = "cloudfront-keyvaluestore";
const publisherPolicy = new DataAwsIamPolicyDocument(stack, "publisher_access", {
  statement: [
    {
      effect: "Allow", actions: ["s3:GetObject", "s3:PutObject"], resources: [objects],
      condition: [{ test: "StringEquals", variable: "aws:SourceVpce", values: [endpoint.id] }],
    },
    {
      effect: "Allow", actions: [`${key}:DescribeKeyValueStore`, `${key}:GetKey`, `${key}:PutKey`],
      resources: [store.arn],
    },
  ],
});
new IamUserPolicy(stack, "publisher_policy", { user: user.name, policy: publisherPolicy.json });

const originPolicy = new DataAwsIamPolicyDocument(stack, "origin_access", {
  statement: [
    {
      effect: "Allow", principals: [{ type: "Service", identifiers: ["cloudfront.amazonaws.com"] }],
      actions: ["s3:GetObject"], resources: [objects],
      condition: [{ test: "StringEquals", variable: "AWS:SourceArn", values: [distribution.arn] }],
    },
    {
      effect: "Deny", principals: [{ type: "AWS", identifiers: [user.arn] }],
      actions: ["s3:PutObject"], resources: [objects],
      condition: [{ test: "StringNotEquals", variable: "s3:if-none-match", values: ["*"] }],
    },
  ],
});
new S3BucketPolicy(stack, "origin_policy", {
  bucket: bucket.id,
  dependsOn: [privateBucket],
  policy: originPolicy.json,
});
new TerraformOutput(stack, "distribution_domain", { value: distribution.domainName });
new TerraformOutput(stack, "release_store_arn", { value: store.arn });
app.synth();
copyFileSync(".build/terraform/stacks/site/cdk.tf.json", "cdk.tf.json");
