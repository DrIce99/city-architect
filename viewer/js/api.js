// Comunicazione con `cityarch serve`.

async function check(res) {
  if (!res.ok) {
    let msg = res.status + " " + res.statusText;
    try { msg = (await res.json()).error || msg; } catch (_) {}
    throw new Error(msg);
  }
  return res;
}

export async function getState() {
  return (await check(await fetch("/api/state"))).json();
}

export async function saveProject(project) {
  const res = await fetch("/api/project", {
    method: "PUT",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(project, null, 2),
  });
  return (await check(res)).json();
}

export async function runStep(step) {
  return (await check(await fetch("/api/run/" + encodeURIComponent(step), { method: "POST" }))).json();
}

// Raster binario little-endian: "u8" o "u16".
export async function getRaster(kind, file, dtype) {
  const buf = await (await check(await fetch(`/files/${kind}/${encodeURIComponent(file)}`))).arrayBuffer();
  if (dtype === "u16") {
    const dv = new DataView(buf);
    const out = new Uint16Array(buf.byteLength / 2);
    for (let i = 0; i < out.length; i++) out[i] = dv.getUint16(i * 2, true);
    return out;
  }
  return new Uint8Array(buf);
}
