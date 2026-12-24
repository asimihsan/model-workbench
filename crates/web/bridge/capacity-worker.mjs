// Observe the memory of the unmodified production worker in this test worker.
let memory;
for (const method of ["instantiate", "instantiateStreaming"]) {
  const original = WebAssembly[method];
  if (!original) continue;
  WebAssembly[method] = async function (...args) {
    const result = await Reflect.apply(original, WebAssembly, args);
    const exported = (result.instance ?? result).exports.memory;
    if (exported instanceof WebAssembly.Memory) memory = exported;
    return result;
  };
}

const send = self.postMessage.bind(self);
self.postMessage = (data, ...args) => {
  const message = JSON.parse(data);
  if (message.type === "ready" || message.type === "result") {
    send(JSON.stringify({
      type: "memory-sample",
      requestType: message.type,
      id: message.id,
      wasmBytes: memory?.buffer.byteLength ?? null,
    }));
  }
  send(data, ...args);
};

await import("./pkg/engine-worker.js");
