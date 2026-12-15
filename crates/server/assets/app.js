// 실시간 검색, 코드 복사 버튼, 서비스 워커 등록.
(function () {
  "use strict";

  // --- 서비스 워커 (HTTPS 또는 localhost에서만 동작)
  if ("serviceWorker" in navigator && (location.protocol === "https:" || location.hostname === "localhost" || location.hostname === "127.0.0.1")) {
    navigator.serviceWorker.register("/sw.js").catch(function () {});
  }

  // --- 코드 블록 복사 버튼
  function copyText(text) {
    if (navigator.clipboard && window.isSecureContext) return navigator.clipboard.writeText(text);
    return new Promise(function (resolve, reject) {
      var ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      try { document.execCommand("copy") ? resolve() : reject(); } catch (e) { reject(e); }
      document.body.removeChild(ta);
    });
  }

  function addCopyButtons(root) {
    root.querySelectorAll(".md pre").forEach(function (pre) {
      if (pre.querySelector(".copy")) return;
      var btn = document.createElement("button");
      btn.type = "button";
      btn.className = "copy";
      btn.textContent = "복사";
      btn.addEventListener("click", function (ev) {
        ev.preventDefault();
        var code = pre.querySelector("code");
        copyText((code || pre).innerText.replace(/\n$/, "")).then(function () {
          btn.textContent = "복사됨";
          btn.classList.add("done");
          setTimeout(function () { btn.textContent = "복사"; btn.classList.remove("done"); }, 1500);
        }, function () { btn.textContent = "실패"; });
      });
      pre.appendChild(btn);
    });
  }
  addCopyButtons(document);

  // 날짜 칸이 비어 있으면 오늘(이 기기 기준)로 채운다.
  document.querySelectorAll('input[type="date"][data-today]').forEach(function (el) {
    if (el.value) return;
    var d = new Date();
    el.value = d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
  });

  // 대시보드 카드 숨기기 (이 기기에 기억)
  document.querySelectorAll(".card[data-card]").forEach(function (card) {
    var btn = card.querySelector(".fold");
    if (!btn) return;
    var key = "ewm.fold." + card.getAttribute("data-card");
    function apply(folded) {
      card.classList.toggle("folded", folded);
      btn.textContent = folded ? "보이기" : "숨기기";
      btn.setAttribute("aria-expanded", folded ? "false" : "true");
    }
    var saved = false;
    try { saved = localStorage.getItem(key) === "1"; } catch (e) {}
    apply(saved);
    btn.addEventListener("click", function (ev) {
      ev.preventDefault();
      ev.stopPropagation();
      var f = !card.classList.contains("folded");
      apply(f);
      try { localStorage.setItem(key, f ? "1" : "0"); } catch (e) {}
    });
  });

  // 저장 버튼 두 번 누름 방지
  document.querySelectorAll("form.form").forEach(function (f) {
    f.addEventListener("submit", function () {
      var b = f.querySelector('button[type="submit"]');
      if (b) { setTimeout(function () { b.disabled = true; b.textContent = "저장 중…"; }, 0); }
    });
  });

  // --- 실시간 검색 (통합 검색 화면)
  var results = document.getElementById("results");
  var input = document.getElementById("q");
  if (!results || !input) return;
  var form = input.form;
  var kindInput = form.querySelector('input[name="kind"]');
  var kind = kindInput ? kindInput.value : "";
  var timer = null;
  var seq = 0;

  function load(pushUrl) {
    var q = input.value;
    var params = new URLSearchParams();
    if (q) params.set("q", q);
    if (kind) params.set("kind", kind);
    var my = ++seq;
    fetch("/search/results?" + params.toString(), { headers: { "X-Partial": "1" } })
      .then(function (r) { return r.text(); })
      .then(function (html) {
        if (my !== seq) return; // 늦게 온 응답은 버린다
        results.innerHTML = html;
        var url = "/search" + (params.toString() ? "?" + params.toString() : "");
        if (pushUrl) history.pushState(null, "", url); else history.replaceState(null, "", url);
        document.title = (q ? q + " - 검색" : "통합 검색") + " · 업무 관리";
      })
      .catch(function () {});
  }

  input.addEventListener("input", function () {
    clearTimeout(timer);
    timer = setTimeout(function () { load(false); }, 180);
  });
  form.addEventListener("submit", function (ev) {
    ev.preventDefault();
    clearTimeout(timer);
    input.blur(); // 아이폰에서 키보드 닫기
    load(false);
  });
  results.addEventListener("click", function (ev) {
    var a = ev.target.closest("a[data-kind]");
    if (!a) return;
    ev.preventDefault();
    kind = a.getAttribute("data-kind");
    if (kindInput) kindInput.value = kind;
    load(true);
  });
  window.addEventListener("popstate", function () { location.reload(); });
})();
