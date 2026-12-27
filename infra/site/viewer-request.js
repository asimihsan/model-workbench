import cf from "cloudfront";

const releases = cf.kvs();

function encodeQueryPart(part) {
    // CloudFront can supply already-escaped query string components.
    return encodeURIComponent(part).replace(/%25([0-9a-fA-F]{2})/g, "%$1").replace(/%2B/g, "+");
}

function redirect(request, location, statusCode) {
    const query = request.querystring || {};
    const fields = [];
    Object.keys(query).forEach(function (name) {
        const entry = query[name];
        const values = entry.multiValue || [entry];
        values.forEach(function (item) {
            fields.push(encodeQueryPart(name) + "=" + encodeQueryPart(item.value));
        });
    });
    const suffix = fields.length ? "?" + fields.join("&") : "";
    return {
        statusCode,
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
        return redirect(request, "https://modelworkbench.dev" + uri, 308);
    }
    if (uri.endsWith("/")) {
        uri += "index.html";
    } else if (!uri.endsWith("/LICENSE") && !uri.slice(uri.lastIndexOf("/") + 1).includes(".")) {
        return redirect(request, uri + "/", 308);
    }

    if (!uri.startsWith("/releases/")) {
        try {
            const revision = await releases.get("current");
            if (!/^[0-9a-f]{40}$/.test(revision)) {
                throw new Error("Invalid release revision");
            }
            const prefix = "/releases/" + revision;
            if (request.uri === "/workbench/" || request.uri === "/workbench/index.html") {
                return redirect(request, prefix + request.uri, 307);
            }
            uri = prefix + uri;
        } catch (_error) {
            return { statusCode: 503, statusDescription: "Site release unavailable" };
        }
    }
    request.uri = uri;
    return request;
}
