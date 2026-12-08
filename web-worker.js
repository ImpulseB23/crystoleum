// Serves the site's files, and answers the download button itself: the browser is sent
// straight to the newest published installer, so the download starts without the visitor
// ever seeing where it's stored. Before the first release exists it sends them back to the
// page, which says so.
const INSTALLER = "https://github.com/ImpulseB23/crystoleum/releases/latest/download/Crystoleum-Setup-x64.exe";

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/download/windows") {
      // A published installer answers with a redirect to the file; anything else means
      // there's nothing to download yet.
      const probe = await fetch(INSTALLER, { method: "HEAD", redirect: "manual" });
      const published = probe.status >= 300 && probe.status < 400;
      return Response.redirect(published ? INSTALLER : new URL("/?soon", url).href, 302);
    }
    return env.ASSETS.fetch(request);
  },
};
