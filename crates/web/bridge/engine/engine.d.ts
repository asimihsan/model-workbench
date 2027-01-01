// The subset of the wasm-bindgen engine module imported by the Worker.
export default function init(): Promise<unknown>;
export class WorkbenchSession {
  execute(request: string): string;
  presentation_sha256(): string | undefined;
}
