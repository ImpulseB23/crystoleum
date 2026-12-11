// Serves the site's files, and answers the download links itself: the browser is sent
// straight to the newest published file, so the download starts without the visitor
// ever seeing where it's stored. Before the first release exists it sends them back to the
// page, which says so.
const LATEST = "https://github.com/ImpulseB23/crystoleum/releases/latest/download/";
const DOWNLOADS = {
  "/download/windows": `${LATEST}Crystoleum-Setup-x64.exe`,
  "/download/streamdeck": `${LATEST}Crystoleum.streamDeckPlugin`,
};

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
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
