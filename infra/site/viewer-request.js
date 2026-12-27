import cf from "cloudfront";

const releases = cf.kvs();

async function handler(event) {
    const request = event.request;
    let uri = request.uri;
    if (uri.startsWith("//")) {
        return { statusCode: 400 };
    }
    if (uri.endsWith("/")) {
        uri += "index.html";
    } else if (!uri.endsWith("/LICENSE") && !uri.slice(uri.lastIndexOf("/") + 1).includes(".")) {
        return { statusCode: 308, headers: { location: { value: uri + "/" } } };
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
