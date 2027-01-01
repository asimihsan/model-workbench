import type {Report} from "./owned-enumeration-v1.js";

declare const report: Report;
const pageLimit: number = report.limit;
const workLimit: string = report.work.limit;
// @ts-expect-error The page limit is a number.
const stringPageLimit: string = report.limit;
// @ts-expect-error The work limit is a canonical decimal string.
const numericWorkLimit: number = report.work.limit;
void [pageLimit, workLimit];
