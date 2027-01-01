import type {BundleRequest} from "./bundle-request.mjs";
import type {BundleReply} from "./bundle-reply.mjs";
import type {DescribeReply} from "./describe-reply.mjs";

const valid: BundleRequest = {operation:"resolve_bundle",entry:"app",
  bundle:{schema:"model-workbench/source-bundle/v1",sources:[]}};
// @ts-expect-error The engine consumes a record, even though the tool accepts artifact text.
const rawString: BundleRequest = {...valid,bundle:"{}"};
declare const description: Extract<DescribeReply,{ok:true}>;
// @ts-expect-error An inventory cannot answer a bundle resolution.
const wrongFamily: BundleReply = description;
