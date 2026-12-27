import { App, TerraformStack, S3Backend, TerraformOutput, Fn, Token } from "cdktn";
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
import { IamUser } from "@cdktn/provider-aws/lib/iam-user";
import { IamUserPolicy } from "@cdktn/provider-aws/lib/iam-user-policy";
import { readFileSync, writeFileSync } from "node:fs";

const domain = "modelworkbench.dev";
const account = "519160639284";
const region = "us-east-2";
const bucketName = `modelworkbench-site-${account}`;
const endpoint = "vpce-069bf33a49c79c5ae";
const publicDns = process.env.MODELWORKBENCH_PUBLIC_DNS === "true";
const app = new App();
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
  lifecycle: { createBeforeDestroy: true },
});
function certificateRecord(field: "resource_record_name" | "resource_record_value"): string {
  return Token.asString(Fn.lookupNested(Fn.tolist(cert.domainValidationOptions), [0, field]));
}

const validation = new Route53Record(stack, "validation_record", {
  zoneId: zone.zoneId,
  name: certificateRecord("resource_record_name"),
  type: "CNAME", ttl: 60,
  records: [certificateRecord("resource_record_value")],
});
const certificate = new AcmCertificateValidation(stack, "validation", {
  provider: virginia, certificateArn: cert.arn, validationRecordFqdns: [validation.fqdn],
});
const distribution = new CloudfrontDistribution(stack, "distribution", {
  enabled: true, isIpv6Enabled: true, priceClass: "PriceClass_100",
  aliases: publicDns ? [domain] : [],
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
for (const type of publicDns ? ["A", "AAAA"] : []) {
  new Route53Record(stack, `alias_${type}`, {
    zoneId: zone.zoneId, name: domain, type,
    alias: { name: distribution.domainName, zoneId: distribution.hostedZoneId, evaluateTargetHealth: false },
  });
}

const user = new IamUser(stack, "publisher", { name: "modelworkbench-site-publisher" });
const objects = `${bucket.arn}/releases/*`;
const key = "cloudfront-keyvaluestore";
new IamUserPolicy(stack, "publisher_policy", {
  user: user.name,
  policy: Fn.jsonencode({ Version: "2012-10-17", Statement: [
    {
      Effect: "Allow", Action: ["s3:GetObject", "s3:PutObject"], Resource: objects,
      Condition: { StringEquals: { "aws:SourceVpce": endpoint } },
    },
    {
      Effect: "Allow", Action: [`${key}:DescribeKeyValueStore`, `${key}:GetKey`, `${key}:PutKey`],
      Resource: store.arn,
    },
  ] }),
});
new S3BucketPolicy(stack, "origin_policy", {
  bucket: bucket.id,
  dependsOn: [privateBucket],
  policy: Fn.jsonencode({ Version: "2012-10-17", Statement: [
    {
      Effect: "Allow", Principal: { Service: "cloudfront.amazonaws.com" },
      Action: "s3:GetObject", Resource: objects,
      Condition: { StringEquals: { "AWS:SourceArn": distribution.arn } },
    },
    {
      Effect: "Deny", Principal: { AWS: user.arn }, Action: "s3:PutObject", Resource: objects,
      Condition: { StringNotEquals: { "s3:if-none-match": "*" } },
    },
  ] }),
});
new TerraformOutput(stack, "distribution_domain", { value: distribution.domainName });
new TerraformOutput(stack, "release_store_arn", { value: store.arn });
writeFileSync("cdk.tf.json", JSON.stringify(stack.toTerraform(), null, 2) + "\n");
