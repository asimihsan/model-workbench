import cf from "cloudfront";

const releases = cf.kvs();

function redirect(request, location) {
    const query = request.querystring || {};
    const fields = [];
    for (const name of Object.keys(query)) {
        const entry = query[name];
        for (const item of entry.multiValue || [entry]) {
            fields.push(encodeURIComponent(name) + "=" + encodeURIComponent(item.value));
        }
    }
    const suffix = fields.length ? "?" + fields.join("&") : "";
    return {
        statusCode: 308,
        headers: { location: { value: location + suffix } },
    };
}

async function handler(event) {
    const request = event.request;
    let uri = request.uri;
    if (uri.startsWith("//")) {
        return { statusCode: 400 };
    }
    const host = request.headers && request.headers.host;
    if (host && host.value === "www.modelworkbench.dev") {
        return redirect(request, "https://modelworkbench.dev" + uri);
    }
    if (uri.endsWith("/")) {
        uri += "index.html";
    } else if (!uri.endsWith("/LICENSE") && !uri.slice(uri.lastIndexOf("/") + 1).includes(".")) {
        return redirect(request, uri + "/");
    }

    if (!uri.startsWith("/releases/")) {
        try {
            const revision = await releases.get("current");
            if (!/^[0-9a-f]{40}$/.test(revision)) {
                throw new Error("Invalid release revision");
            }
            uri = "/releases/" + revision + uri;
        } catch {
            return { statusCode: 503, statusDescription: "Site release unavailable" };
        }
    }
    request.uri = uri;
    return request;
}
