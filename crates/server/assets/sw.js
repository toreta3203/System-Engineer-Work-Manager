// 서비스 워커: 화면 틀(CSS, JS, 아이콘)만 저장해 두고, 데이터는 항상 서버에서 받는다.
const CACHE = "ewm-v53";
const SHELL = ["/static/app.css", "/static/themes.css", "/static/fonts/pretendard.woff2", "/static/app.js", "/icons/icon-192.png", "/apple-touch-icon.png"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  if (SHELL.includes(url.pathname)) {
    // 틀: 네트워크 우선, 안 되면 저장본
    e.respondWith(
      fetch(e.request).then((r) => {
        const copy = r.clone();
        caches.open(CACHE).then((c) => c.put(e.request, copy));
        return r;
      }).catch(() => caches.match(e.request))
    );
    return;
  }
  if (e.request.mode === "navigate") {
    e.respondWith(
      fetch(e.request).catch(() =>
        new Response(
          '<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">' +
          '<body style="font-family:-apple-system,sans-serif;padding:2rem;text-align:center">' +
          "<h2>서버에 연결할 수 없습니다</h2><p>Tailscale이 켜져 있는지, Mac mini가 켜져 있는지 확인하세요.</p>" +
          '<button onclick="location.reload()">다시 시도</button></body>',
          { headers: { "Content-Type": "text/html; charset=utf-8" } }
        )
      )
    );
  }
});
