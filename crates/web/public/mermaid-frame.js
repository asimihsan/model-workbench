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
      // Start with both participants in view, even in a narrow evidence
      // column. Keep the size control reachable while panning a long trace.
      const toggle = document.createElement("button");
      toggle.style.cssText = "font:600 14px system-ui;padding:7px 12px;background:white;color:#254fd3;border:1px solid #b2c2dc;border-radius:5px";
      const pane = document.createElement("div");
      pane.style.cssText = "overflow:auto;min-height:0";
      pane.tabIndex = 0;
      pane.setAttribute("role", "region");
      pane.setAttribute("aria-label", "Execution diagram");
      document.body.style.cssText = "box-sizing:border-box;margin:0;padding:5px;height:100vh;display:flex;align-items:start;flex-direction:column;gap:6px";
      pane.style.width = "100%";
      image.style.cssText = "display:block;height:auto;margin:auto";
      const size = fit => {
        image.style.maxWidth = fit ? "100%" : "none";
        toggle.textContent = fit ? "Actual size" : "Fit width";
      };
      size(true);
      toggle.onclick = () => size(image.style.maxWidth === "none");
      pane.append(image);
      document.body.replaceChildren(toggle, pane);
      port.postMessage(true);
    } finally { URL.revokeObjectURL(url); }
  } catch { port.postMessage(false); }
}, {once:true});
