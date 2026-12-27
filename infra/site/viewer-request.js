import cf from "cloudfront";

const releases = cf.kvs();

function redirect(request, location) {
    const query = Object.entries(request.querystring ?? {}).flatMap(([name, entry]) =>
        (entry.multiValue ?? [entry]).map(({ value }) =>
            encodeURIComponent(name) + "=" + encodeURIComponent(value)
        )
    ).join("&");
    return {
        statusCode: 308,
        headers: { location: { value: location + (query ? "?" + query : "") } },
    };
}

async function handler(event) {
    const request = event.request;
    let uri = request.uri;
    if (uri.startsWith("//")) {
        return { statusCode: 400 };
    }
    if (request.headers?.host?.value === "www.modelworkbench.dev") {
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
