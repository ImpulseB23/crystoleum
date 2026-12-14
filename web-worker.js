// Serves the site's files, and answers the download links itself: the browser is sent
// straight to the newest published file, so the download starts without the visitor
// ever seeing where it's stored. Before the first release exists it sends them back to the
// page, which says so.
const LATEST = "https://github.com/ImpulseB23/crystoleum/releases/latest/download/";
const DOWNLOADS = {
  "/download/windows": `${LATEST}Crystoleum-Setup-x64.exe`,
  "/download/streamdeck": `${LATEST}Crystoleum.streamDeckPlugin`,
};

// The page shows which version the button downloads. The update feed the app itself
// reads already says, so it is asked at most once every few minutes.
async function version(request, ctx) {
  const cache = caches.default;
  const hit = await cache.match(request);
  if (hit) return hit;
  const feed = await fetch(`${LATEST}latest.json`);
  if (!feed.ok) return Response.json({ version: null }, { headers: { "Cache-Control": "no-store" } });
  const { version, pub_date } = await feed.json();
  const response = Response.json({ version, date: pub_date }, { headers: { "Cache-Control": "public, max-age=300" } });
  ctx.waitUntil(cache.put(request, response.clone()));
  return response;
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    if (url.pathname === "/version.json") return version(request, ctx);
    const file = DOWNLOADS[url.pathname];
    if (file) {
      // A published file answers with a redirect to the file; anything else means
      // there's nothing to download yet.
      const probe = await fetch(file, { method: "HEAD", redirect: "manual" });
      const published = probe.status >= 300 && probe.status < 400;
      return Response.redirect(published ? file : new URL("/?soon", url).href, 302);
    }
    return env.ASSETS.fetch(request);
  },
};
