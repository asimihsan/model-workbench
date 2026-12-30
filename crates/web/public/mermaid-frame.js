// Opaque-origin frame with no network access. Render only generated
// sequence diagrams, then display the SVG as an image without scripting.
window.addEventListener("message", async event => {
  if (event.source !== parent || !event.ports[0]) return;
  const port = event.ports[0];
  try {
    mermaid.initialize({startOnLoad:false,securityLevel:"strict",suppressErrorRendering:true,
      sequence:{useMaxWidth:false},maxTextSize:49152});
    const {svg} = await mermaid.render("execution", event.data);
    const image = new Image();
    image.alt = "Sequence of actions in this replay. The witness lists each step as text.";
    const url = URL.createObjectURL(new Blob([svg],{type:"image/svg+xml"}));
    try {
      image.src = url;
      await image.decode();
      document.body.replaceChildren(image);
      port.postMessage(true);
    } finally { URL.revokeObjectURL(url); }
  } catch { port.postMessage(false); }
}, {once:true});
