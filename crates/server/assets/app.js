// 화면 본문(main)의 처음 HTML 을 기억해 둔다: 부분 갱신 때 바뀐 부분만 고르는 데 쓴다 (다른 스크립트가 손대기 전에)
(function () {
  var m = document.querySelector("main");
  if (m) Array.prototype.forEach.call(m.children, function (n) { n.__src = n.outerHTML; });
})();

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

  // --- 저장 후 계속 작성: 화면 이동 없이 저장하고 그대로 이어서 쓴다
  var STAY_KEY = "ewm-stay";
  function fieldNames(form) {
    return Array.prototype.map.call(form.querySelectorAll("input[name], textarea[name], select[name]"), function (e) { return e.name; })
      .filter(function (n) { return n !== "version" && n !== "stay"; }).sort().join("|");
  }
  function stripSaved(u) {
    u.searchParams.delete("saved");
    history.replaceState(history.state, "", u.pathname + u.search + u.hash);
  }
  function staySave(f, b) {
    if (f.__saving) return;
    if (!window.fetch || !window.DOMParser || !window.URLSearchParams) {
      var h = document.createElement("input"); h.type = "hidden"; h.name = b.name; h.value = b.value; f.appendChild(h); f.submit(); return;
    }
    f.__saving = true;
    var st = f.querySelector(".save-status"), label = b.textContent;
    b.disabled = true; b.classList.add("is-busy"); b.textContent = b.getAttribute("data-busy") || "저장 중…";
    if (st) st.textContent = "";
    var fd = new FormData(f); fd.set(b.name, b.value);
    var snap = {};
    f.querySelectorAll("textarea[name]").forEach(function (t) { snap[t.name] = t.value; });
    function done() { f.__saving = false; b.disabled = false; b.classList.remove("is-busy"); b.textContent = label; }
    fetch(f.action, { method: "POST", body: new URLSearchParams(fd), credentials: "same-origin" })
      .then(function (r) { return r.text().then(function (html) { return { r: r, html: html }; }); })
      .then(function (x) {
        var u = new URL(x.r.url, location.href), t = u.searchParams.get("saved");
        var nf = new DOMParser().parseFromString(x.html, "text/html").querySelector("main form.form");
        if (!x.r.ok || !x.r.redirected || !t || !nf) {
          // 입력 오류·충돌 화면: 평소처럼 그 화면으로 간다 (저장은 일어나지 않았다)
          var h = document.createElement("input"); h.type = "hidden"; h.name = b.name; h.value = b.value; f.appendChild(h);
          f.submit();
          return;
        }
        if (f.getAttribute("action") === nf.getAttribute("action") && fieldNames(f) === fieldNames(nf)) {
          // 같은 양식: 새 버전만 받고, 저장 중에 손대지 않은 칸은 서버가 정리한 값으로 맞춘다
          var nv = nf.querySelector("input[name=version]"), v = f.querySelector("input[name=version]");
          if (nv && v) v.value = nv.value;
          nf.querySelectorAll("textarea[name]").forEach(function (nt) {
            var el = f.querySelector('textarea[name="' + CSS.escape(nt.name) + '"]');
            if (el && el.value === snap[nt.name] && el.value !== nt.value) el.value = nt.value;
          });
          stripSaved(u);
          done();
          if (st) st.textContent = "저장됨 " + t;
        } else {
          // 새 문서·새 섹션: 수정 화면으로 옮기되 펼친 묶음과 위치를 그대로 둔다
          var open = [];
          document.querySelectorAll("details.fgroup").forEach(function (d) {
            var s = d.querySelector(".fgroup-title");
            if (d.open && s) open.push(s.textContent.replace(/ · 추가$/, ""));
          });
          try { sessionStorage.setItem(STAY_KEY, JSON.stringify({ u: u.pathname + u.search, y: window.scrollY, open: open, t: t })); } catch (e) {}
          location.replace(u.href);
        }
      })
      .catch(function () { done(); if (st) st.textContent = "저장하지 못하였습니다. 다시 시도하십시오."; });
  }
  (function () {
    var raw = null;
    try { raw = sessionStorage.getItem(STAY_KEY); sessionStorage.removeItem(STAY_KEY); } catch (e) {}
    var stay = null;
    try { stay = raw && JSON.parse(raw); } catch (e) {}
    var here = new URL(location.href);
    if (stay && stay.u === here.pathname + here.search) {
      document.querySelectorAll("details.fgroup").forEach(function (d) {
        var s = d.querySelector(".fgroup-title");
        if (s) d.open = stay.open.indexOf(s.textContent.replace(/ · 추가$/, "")) >= 0;
      });
      window.scrollTo(0, stay.y || 0);
      var st = document.querySelector("form.form .save-status");
      if (st) st.textContent = "저장됨 " + stay.t;
      var nb = document.querySelector("main .notice.tone-ok");
      if (nb && /^저장됨/.test(nb.textContent.trim())) nb.remove();
    }
    if (here.searchParams.has("saved") && document.querySelector("form.form .save-status")) stripSaved(here);
  })();
  // Ctrl/⌘+S: 저장 후 계속 작성
  document.addEventListener("keydown", function (ev) {
    if (!(ev.metaKey || ev.ctrlKey) || ev.altKey || ev.shiftKey || (ev.key !== "s" && ev.key !== "S")) return;
    var b = document.querySelector("form.form button[data-stay]");
    if (!b) return;
    ev.preventDefault();
    b.click();
  });

  // 저장 버튼 두 번 누름 방지
  document.querySelectorAll("form.form").forEach(function (f) {
    f.addEventListener("submit", function (ev) {
      var b = ev.submitter || f.querySelector('button[type="submit"]');
      if (!b) return;
      if (b.hasAttribute("data-stay")) { ev.preventDefault(); staySave(f, b); return; }
      var busy = b.getAttribute("data-busy") || "저장 중…";
      // 누른 버튼의 name=value 가 함께 가도록, 끄기 전에 숨은 칸으로 옮긴다
      if (b.name) {
        var h = document.createElement("input");
        h.type = "hidden"; h.name = b.name; h.value = b.value;
        f.appendChild(h);
      }
      setTimeout(function () {
        if (ev.defaultPrevented) return; // 페이지 이동 없이 처리하는 양식(할 일 등)
        f.querySelectorAll('button[type="submit"]').forEach(function (x) { x.disabled = true; });
        b.textContent = busy;
        b.classList.add("is-busy");
        if (!document.querySelector(".progress")) {
          var bar = document.createElement("div");
          bar.className = "progress";
          bar.setAttribute("role", "progressbar");
          bar.setAttribute("aria-label", busy);
          document.body.appendChild(bar);
        }
      }, 0);
    });
  });

  // 뒤로 가기로 돌아왔을 때 버튼이 꺼진 채 남지 않게
  window.addEventListener("pageshow", function (ev) {
    if (!ev.persisted) return;
    document.querySelectorAll(".progress").forEach(function (x) { x.remove(); });
    document.querySelectorAll("button.is-busy, form.form button:disabled").forEach(function (x) { x.disabled = false; x.classList.remove("is-busy"); });
  });

  // --- ⓘ 설명: 누를 때만 펼친다
  document.addEventListener("click", function (ev) {
    var btn = ev.target.closest("button.info");
    if (!btn) return;
    ev.preventDefault();
    ev.stopPropagation();
    var hint = null;
    var group = btn.closest("details.fgroup");
    if (group && btn.parentElement.tagName === "SUMMARY") {
      hint = group.querySelector(":scope > .fgroup-body > .hint");
      group.open = true;
    } else {
      var host = btn.closest(".field") || btn.parentElement;
      hint = host.querySelector(".hint");
    }
    if (!hint) return;
    hint.hidden = !hint.hidden;
    btn.setAttribute("aria-expanded", hint.hidden ? "false" : "true");
  }, true);

  // --- 입력 칸 묶음(토글): 안에 내용이 있으면 '작성됨'
  document.querySelectorAll("details.fgroup").forEach(function (d) {
    var mark = d.querySelector(":scope > summary .filled");
    if (!mark) return;
    function update(ev) {
      // 한글 조합 중에는 화면을 건드리지 않는다 (조합이 끊겨 자모가 따로 들어가는 것을 막음)
      if (ev && ev.isComposing) return;
      var any = Array.prototype.some.call(
        d.querySelectorAll(".fgroup-body input:not([type=hidden]):not([type=checkbox]), .fgroup-body textarea, .fgroup-body select:not([name$=\"_format\"])"),
        function (el) { return el.value.trim() !== ""; });
      mark.hidden = !any;
    }
    d.addEventListener("input", update);
    d.addEventListener("change", update);
    d.addEventListener("compositionend", function () { update(); });
  });
  // 주소의 #이름 이 접힌 묶음이면 펼친다
  if (location.hash.length > 1) {
    var target = document.getElementById(decodeURIComponent(location.hash.slice(1)));
    if (target && target.tagName === "DETAILS") target.open = true;
  }

  // --- 선택지 자동완성 (combobox): 부분 일치·초성·대소문자 무시, Tab/↓ 로 후보 이동, Enter 로 넣기
  var CHO = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
  function cho(s) { var o = ""; for (var i = 0; i < s.length; i++) { var c = s.charCodeAt(i); o += c >= 0xac00 && c <= 0xd7a3 ? CHO[Math.floor((c - 0xac00) / 588)] : s[i]; } return o; }
  function normKey(s) { return s.toLowerCase().replace(/[\s\-_.()/]/g, ""); }
  var FIRST = 12;
  function focusables() {
    return Array.prototype.filter.call(document.querySelectorAll("input, select, textarea, button, a[href], summary, [tabindex]:not([tabindex='-1'])"),
      function (el) { return !el.disabled && el.type !== "hidden" && el.offsetParent !== null && !el.closest(".combo-list"); });
  }
  function nextAfter(el) { var f = focusables(), i = f.indexOf(el); return i >= 0 ? f[i + 1] : null; }
  function initCombo(inp) {
    if (inp.dataset.combo) return;
    inp.dataset.combo = "1";
    var list = document.getElementById(inp.getAttribute("data-choices"));
    if (!list) return;
    var combo = inp.closest(".combo") || inp.parentElement;
    var multi = inp.hasAttribute("data-multi");
    var opts = Array.prototype.slice.call(list.querySelectorAll("li[data-v]"));
    opts.forEach(function (o, i) { o._k = normKey(o.getAttribute("data-v")); o._c = cho(o.getAttribute("data-v").toLowerCase()); o._i = i; });
    var more = document.createElement("li");
    more.className = "combo-more"; more.setAttribute("role", "option"); more.tabIndex = -1;
    list.appendChild(more);
    var showAll = false, muting = false;
    function fire() { muting = true; inp.dispatchEvent(new Event("input", { bubbles: true })); muting = false; }
    function parts() { return inp.value.split(","); }
    function query() { var p = parts(); return (multi ? p[p.length - 1] : inp.value).trim(); }
    function visible() { return opts.filter(function (o) { return !o.hidden; }); }
    function setOpen(on) { list.hidden = !on; inp.setAttribute("aria-expanded", on ? "true" : "false"); if (!on) { inp.removeAttribute("aria-activedescendant"); showAll = false; } }
    function filter() {
      var raw = query(), q = normKey(raw), qc = /^[ㄱ-ㅎ]+$/.test(raw);
      var chosen = multi ? parts().slice(0, -1).map(function (x) { return normKey(x); }) : [];
      // 고객사에 딸린 선택지(프로젝트명): 고객사가 있으면 그 고객사 것만
      var dep = inp.getAttribute("data-depends") && inp.form && inp.form.querySelector('[name="' + inp.getAttribute("data-depends") + '"]');
      var depKey = dep ? normKey(dep.value.trim()) : "";
      list.classList.toggle("by-dep", !!depKey);
      var hits = opts.filter(function (o) {
        if (depKey && normKey(o.getAttribute("data-c") || "") !== depKey) return false;
        if (chosen.indexOf(o._k) !== -1) return false;
        if (!q) return true;
        return o._k.indexOf(q) !== -1 || (qc && o._c.indexOf(raw) !== -1);
      });
      if (!multi && q && hits.length === 1 && hits[0]._k === q) hits = []; // 이미 고른 값
      // 앞부분이 맞는 것을 먼저
      hits.sort(function (a, b) { var pa = q && a._k.indexOf(q) === 0 ? 0 : 1, pb = q && b._k.indexOf(q) === 0 ? 0 : 1; return pa - pb || a._i - b._i; });
      var limit = !q && !showAll ? FIRST : hits.length;
      opts.forEach(function (o) { o.hidden = true; o.classList.remove("act"); o.setAttribute("aria-selected", "false"); });
      hits.forEach(function (o, i) { list.insertBefore(o, more); o.hidden = i >= limit; });
      more.hidden = hits.length <= limit;
      more.textContent = "전체 보기 (" + hits.length + ")";
      setOpen(hits.length > 0);
    }
    function activate(o) {
      opts.concat([more]).forEach(function (x) { x.classList.toggle("act", x === o); x.setAttribute("aria-selected", x === o ? "true" : "false"); });
      if (o) { inp.setAttribute("aria-activedescendant", o.id || ""); o.focus({ preventScroll: true }); o.scrollIntoView({ block: "nearest" }); }
    }
    function choose(o) {
      var v = o.getAttribute("data-v");
      if (multi) {
        var p = parts(); p.pop(); p.push(v);
        inp.value = p.map(function (x) { return x.trim(); }).filter(Boolean).join(", ") + ", ";
        fire();
        inp.focus(); filter();
      } else {
        inp.value = v;
        fire();
        setOpen(false);
        var n = nextAfter(inp); if (n) n.focus(); else inp.focus();
      }
    }
    inp.addEventListener("focus", filter);
    inp.addEventListener("input", function () { if (!muting) filter(); });
    inp.addEventListener("keydown", function (ev) {
      var v = visible();
      if (list.hidden || !v.length) return;
      if ((ev.key === "Tab" && !ev.shiftKey && query()) || ev.key === "ArrowDown") { ev.preventDefault(); activate(v[0]); }
      else if (ev.key === "Enter" && query() && v.length === 1) { ev.preventDefault(); choose(v[0]); }
      else if (ev.key === "Escape") { ev.preventDefault(); setOpen(false); }
    });
    list.addEventListener("keydown", function (ev) {
      var o = ev.target.closest("li"); if (!o) return;
      var v = visible(); if (!more.hidden) v = v.concat([more]);
      var i = v.indexOf(o);
      if ((ev.key === "Tab" && !ev.shiftKey) || ev.key === "ArrowDown") {
        if (i < v.length - 1) { ev.preventDefault(); activate(v[i + 1]); }
        else if (ev.key === "ArrowDown") ev.preventDefault();
        else { // 마지막 후보에서 Tab: 다음 입력 칸으로
          ev.preventDefault(); setOpen(false); var n = nextAfter(inp); (n || inp).focus();
        }
      } else if ((ev.key === "Tab" && ev.shiftKey) || ev.key === "ArrowUp") {
        ev.preventDefault();
        if (i > 0) activate(v[i - 1]); else { activate(null); inp.focus(); }
      } else if (ev.key === "Enter" || ev.key === " ") {
        ev.preventDefault();
        if (o === more) { showAll = true; filter(); activate(visible()[FIRST] || visible()[0]); } else choose(o);
      } else if (ev.key === "Escape") { ev.preventDefault(); setOpen(false); inp.focus(); }
    });
    list.addEventListener("mousedown", function (ev) { ev.preventDefault(); });
    list.addEventListener("click", function (ev) {
      var o = ev.target.closest("li"); if (!o) return;
      if (o === more) { showAll = true; filter(); inp.focus(); return; }
      choose(o);
    });
    // 입력 칸과 목록 밖으로 포커스가 나갈 때만 닫는다
    combo.addEventListener("focusout", function (ev) {
      if (ev.relatedTarget && combo.contains(ev.relatedTarget)) return;
      setTimeout(function () { if (!combo.contains(document.activeElement)) setOpen(false); }, 0);
    });
  }
  document.querySelectorAll("input[data-choices]").forEach(initCombo);
  window.ewmCombo = function (root) { root.querySelectorAll("input[data-choices]").forEach(initCombo); };

  // --- 문서 보기: ## 섹션을 토글로. 넓은 화면은 모두 펼침, 폰(좁은 화면)은 첫 섹션만.
  document.querySelectorAll(".md[data-sections]").forEach(function (md) {
    var heads = Array.prototype.filter.call(md.children, function (el) { return el.tagName === "H2"; });
    if (heads.length < 2) return;
    var narrow = window.matchMedia && window.matchMedia("(max-width: 700px)").matches;
    var all = [];
    heads.forEach(function (h, i) {
      var d = document.createElement("details");
      d.className = "dsec";
      d.open = !narrow || i === 0;
      var sum = document.createElement("summary");
      var body = document.createElement("div");
      body.className = "dsec-body";
      md.insertBefore(d, h);
      var next = h.nextSibling;
      sum.appendChild(h);
      var chev = document.createElement("span");
      chev.className = "chev";
      chev.setAttribute("aria-hidden", "true");
      sum.appendChild(chev);
      while (next && !(next.nodeType === 1 && next.tagName === "H2")) {
        var n = next.nextSibling;
        body.appendChild(next);
        next = n;
      }
      d.appendChild(sum);
      d.appendChild(body);
      all.push(d);
    });
    // 작업 문서: 사전 작업·작업 내용·확인 및 점검(예전 이름 작업 전/중/후)을 '작업 계획서' 묶음 안에 넣는다
    if (document.querySelector('.pageacts a[href="/p/workdocs"]')) {
      var PLAN_NAMES = ["사전 작업", "작업 내용", "확인 및 점검", "작업 전", "작업 중", "작업 후"];
      var isPlan = function (d) {
        var t = d.querySelector(":scope > summary h2").textContent.trim().replace(/^\d+(\.\d+)*\.?\s*/, "");
        return PLAN_NAMES.some(function (n) { return t === n || t.indexOf(n + " ") === 0; });
      };
      var start = all.findIndex(isPlan);
      if (start >= 0) {
        var end = start;
        while (end + 1 < all.length && isPlan(all[end + 1])) end++;
        var run = all.slice(start, end + 1);
        var p = document.createElement("details");
        p.className = "dsec dplan";
        var ps = document.createElement("summary");
        var ph = document.createElement("h2");
        ph.textContent = "작업 계획서";
        var pc = document.createElement("span");
        pc.className = "chev"; pc.setAttribute("aria-hidden", "true");
        ps.appendChild(ph); ps.appendChild(pc);
        var pb = document.createElement("div");
        pb.className = "dsec-body";
        md.insertBefore(p, run[0]);
        p.appendChild(ps); p.appendChild(pb);
        run.forEach(function (d) { d.classList.add("dsub"); pb.appendChild(d); });
        p.open = run.some(function (d) { return d.open; });
        if (narrow && p.open) run.forEach(function (d) { d.open = true; });
        all.splice(start, 0, p);
      }
    }
    var bar = document.createElement("div");
    bar.className = "dsec-bar";
    [["모두 펼치기", true], ["모두 접기", false]].forEach(function (x) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "btn secondary small";
      b.textContent = x[0];
      b.addEventListener("click", function () { all.forEach(function (d) { d.open = x[1]; }); });
      bar.appendChild(b);
    });
    md.insertBefore(bar, all[0]);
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
        if (window.ewmTabs) window.ewmTabs(results);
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

// 화면 모드: 누르면 바로 바뀌고 저장된다 (PC·폰 공통)
(function () {
  var form = document.querySelector("form.mode-form");
  if (!form) return;
  var root = document.documentElement;
  var calm = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var timer;
  form.addEventListener("change", function (ev) {
    var mode = ev.target.value;
    if (!calm) { root.classList.add("theme-anim"); clearTimeout(timer); timer = setTimeout(function () { root.classList.remove("theme-anim"); }, 420); }
    root.setAttribute("data-mode", mode);
    form.querySelectorAll(".seg").forEach(function (l) { l.classList.toggle("on", l.querySelector("input").checked); });
    var bg = getComputedStyle(root).getPropertyValue("--bg").trim();
    document.querySelectorAll('meta[name="theme-color"]').forEach(function (m) { if (bg) m.setAttribute("content", bg); });
    fetch(form.action, { method: "POST", headers: { "X-Partial": "1", "Content-Type": "application/x-www-form-urlencoded" }, body: "mode=" + encodeURIComponent(mode) })
      .then(function (r) { if (!r.ok) form.submit(); })
      .catch(function () {});
  });
})();

// IDE 배치: 최근 화면 탭, 보조 패널(이 화면 목차), 패널 접기
(function () {
  var bar = document.querySelector(".tabbar");
  if (!bar) return;
  var root = document.documentElement;
  var KEY = "ewm-tabs", MAX = 7;
  var here = location.pathname + location.search;
  var title = bar.dataset.title || document.title;
  var list = [];
  try { list = JSON.parse(localStorage.getItem(KEY) || "[]"); } catch (e) {}
  if (!Array.isArray(list)) list = [];
  // 같은 화면이면 제목만 고친다. 새 화면은 끝에 붙이고, 넘치면 오래된 것부터 뺀다.
  var found = list.find(function (t) { return t.u === here; });
  if (found) found.t = title; else list.push({ u: here, t: title });
  while (list.length > MAX) { var i = list.findIndex(function (t) { return t.u !== here; }); list.splice(i, 1); }
  function save() { try { localStorage.setItem(KEY, JSON.stringify(list)); } catch (e) {} }
  save();
  var wrap = bar.querySelector(".tabs-open");
  function render() {
    wrap.innerHTML = "";
    list.forEach(function (t) {
      var a = document.createElement("a");
      a.className = "wtab" + (t.u === here ? " on" : "");
      a.href = t.u;
      a.title = t.t;
      var dot = document.createElement("span"); dot.className = "dot";
      var tt = document.createElement("span"); tt.className = "tt"; tt.textContent = t.t;
      a.appendChild(dot); a.appendChild(tt);
      if (t.u !== here) {
        var x = document.createElement("button");
        x.type = "button"; x.className = "x"; x.textContent = "×"; x.setAttribute("aria-label", t.t + " 탭 닫기");
        x.addEventListener("click", function (ev) {
          ev.preventDefault(); ev.stopPropagation();
          list = list.filter(function (o) { return o.u !== t.u; }); save(); render();
        });
        a.appendChild(x);
      }
      wrap.appendChild(a);
    });
    var on = wrap.querySelector(".wtab.on");
    if (on && on.scrollIntoView) on.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  render();

  // 보조 패널 접기 (기억)
  try { if (localStorage.getItem("ewm-aux") === "off") root.classList.add("aux-off"); } catch (e) {}
  var tog = bar.querySelector(".aux-toggle");
  if (tog) tog.addEventListener("click", function () {
    var off = root.classList.toggle("aux-off");
    try { localStorage.setItem("ewm-aux", off ? "off" : "on"); } catch (e) {}
  });

  // 이 화면 목차: 본문 제목들
  var toc = document.querySelector(".aux-toc");
  if (!toc) return;
  var heads = Array.prototype.slice.call(document.querySelectorAll("main h2, main .md h3")).slice(0, 40);
  var n = 0;
  heads.forEach(function (h) {
    var text = (h.textContent || "").trim();
    if (!text) return;
    if (!h.id) h.id = "s-" + (++n);
    var a = document.createElement("a");
    a.href = "#" + h.id;
    a.textContent = text;
    a.title = text;
    if (h.tagName === "H3") a.className = "sub";
    a.addEventListener("click", function (ev) {
      ev.preventDefault();
      var d = h.closest("details");
      if (d && !d.open) d.open = true;
      h.scrollIntoView({ behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth", block: "start" });
    });
    toc.appendChild(a);
  });
  if (!toc.children.length) { var head = toc.previousElementSibling; if (head) head.hidden = true; }
})();

// 명령 팔레트 (Ctrl+K / ⌘K): 메뉴 이동, 새 문서, 문서 검색
(function () {
  var opener = document.querySelector("[data-cmdk]");
  var nav = Array.prototype.slice.call(document.querySelectorAll(".side .sitem"));
  if (!opener && !nav.length) return;
  var SEARCH = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20.5 20.5l-4.55-4.55"></path></svg>';
  var DOC = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h6"></path></svg>';
  var PLUS = '<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14"></path></svg>';
  var root = document.createElement("div");
  root.className = "cmdk";
  root.hidden = true;
  root.innerHTML = '<div class="cmdk-box" role="dialog" aria-modal="true" aria-label="검색 또는 이동">' +
    '<div class="cmdk-in">' + SEARCH + '<input type="text" placeholder="메뉴, 문서, 명령어를 검색하십시오" aria-label="검색어" autocomplete="off" spellcheck="false"></div>' +
    '<ul class="cmdk-list" role="listbox"></ul>' +
    '<div class="cmdk-foot"><span><kbd>↑</kbd> <kbd>↓</kbd> 선택</span><span><kbd>Enter</kbd> 열기</span><span><kbd>Esc</kbd> 닫기</span></div></div>';
  document.body.appendChild(root);
  var input = root.querySelector("input"), list = root.querySelector(".cmdk-list");
  var base = nav.map(function (a) {
    var ic = a.querySelector("svg");
    return { title: a.querySelector(".st").textContent.trim(), href: a.getAttribute("href"), icon: ic ? ic.outerHTML : "", group: "이동" };
  });
  base.unshift({ title: "작업 문서 작성", href: "/a/work-new", icon: PLUS, group: "작업", hint: "" });
  base.unshift({ title: "기술 문서 작성", href: "/a/doc-new", icon: PLUS, group: "작업", hint: "" });
  var items = [], sel = 0, seq = 0, timer;
  function esc(s) { return String(s).replace(/[&<>"]/g, function (c) { return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]; }); }
  function render() {
    var html = "", g = "";
    items.forEach(function (it, i) {
      if (it.group !== g) { g = it.group; html += '<li class="cmdk-group" role="presentation">' + esc(g) + "</li>"; }
      html += '<li class="cmdk-item' + (i === sel ? " sel" : "") + '" role="option" data-i="' + i + '" aria-selected="' + (i === sel) + '">' + (it.icon || "") + "<span>" + esc(it.title) + "</span>" + (it.hint ? '<span class="hint2">' + esc(it.hint) + "</span>" : "") + "</li>";
    });
    list.innerHTML = html || '<li class="cmdk-group">결과가 없습니다</li>';
    var s = list.querySelector(".sel");
    if (s) s.scrollIntoView({ block: "nearest" });
  }
  function update() {
    var q = input.value.trim().toLowerCase();
    items = base.filter(function (it) { return !q || it.title.toLowerCase().indexOf(q) >= 0; });
    if (q) items.unshift({ title: "'" + input.value.trim() + "' 통합 검색", href: "/search?q=" + encodeURIComponent(input.value.trim()), icon: SEARCH, group: "검색", hint: "Enter" });
    sel = 0;
    render();
    clearTimeout(timer);
    if (q.length < 2) return;
    var my = ++seq;
    timer = setTimeout(function () {
      fetch("/search/results?kind=doc&q=" + encodeURIComponent(input.value.trim()), { headers: { "X-Partial": "1" } })
        .then(function (r) { return r.text(); })
        .then(function (html) {
          if (my !== seq) return;
          var box = document.createElement("div");
          box.innerHTML = html;
          var docs = Array.prototype.slice.call(box.querySelectorAll(".hit > a")).slice(0, 6).map(function (a) {
            var t = a.querySelector(".hit-title, strong, h3");
            return { title: (t ? t.textContent : a.textContent).trim().slice(0, 80), href: a.getAttribute("href"), icon: DOC, group: "문서" };
          });
          if (!docs.length) return;
          items = items.filter(function (it) { return it.group !== "문서"; }).concat(docs);
          render();
        })
        .catch(function () {});
    }, 160);
  }
  function open() {
    root.hidden = false;
    input.value = "";
    update();
    setTimeout(function () { input.focus(); }, 0);
  }
  function close() { root.hidden = true; }
  function go(i) { var it = items[i]; if (it) { close(); location.href = it.href; } }
  if (opener) opener.addEventListener("click", open);
  document.addEventListener("keydown", function (ev) {
    if ((ev.ctrlKey || ev.metaKey) && (ev.key === "k" || ev.key === "K")) { ev.preventDefault(); root.hidden ? open() : close(); return; }
    if (root.hidden) return;
    if (ev.key === "Escape") { ev.preventDefault(); close(); }
    else if (ev.key === "ArrowDown") { ev.preventDefault(); sel = Math.min(items.length - 1, sel + 1); render(); }
    else if (ev.key === "ArrowUp") { ev.preventDefault(); sel = Math.max(0, sel - 1); render(); }
    else if (ev.key === "Enter") { ev.preventDefault(); go(sel); }
  });
  input.addEventListener("input", update);
  list.addEventListener("click", function (ev) { var li = ev.target.closest(".cmdk-item"); if (li) go(+li.dataset.i); });
  root.addEventListener("mousedown", function (ev) { if (ev.target === root) close(); });
})();

// 밑줄 탭: 선택 표시줄을 이전 탭 자리에서 새 탭으로 부드럽게 옮기고, 넘치면 양끝을 흐리게
(function () {
  var calm = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  function key(nav) { return "ewm-uind:" + Array.prototype.map.call(nav.querySelectorAll(".utab"), function (a) { return a.firstChild ? a.firstChild.textContent.trim() : ""; }).join("|"); }
  function fades(nav) {
    var w = nav.parentElement;
    w.classList.toggle("fl", nav.scrollLeft > 2);
    w.classList.toggle("fr", nav.scrollLeft + nav.clientWidth < nav.scrollWidth - 2);
  }
  function setup(nav) {
    if (nav.dataset.ready) return;
    nav.dataset.ready = "1";
    var ind = nav.querySelector(".uind");
    var on = nav.querySelector(".utab.on");
    nav.classList.add("js");
    function place(a, anim) {
      if (!ind || !a) { if (ind) ind.style.width = "0"; return; }
      if (!anim) ind.style.transition = "none";
      ind.style.width = a.offsetWidth + "px";
      ind.style.transform = "translateX(" + a.offsetLeft + "px)";
      if (!anim) { ind.offsetWidth; ind.style.transition = ""; }
    }
    var k = key(nav), prev = null;
    try { prev = JSON.parse(sessionStorage.getItem(k) || "null"); sessionStorage.removeItem(k); } catch (e) {}
    if (on && on.offsetLeft + on.offsetWidth > nav.clientWidth) nav.scrollLeft = on.offsetLeft - 24;
    if (prev && ind && !calm) {
      ind.style.transition = "none";
      ind.style.width = prev.w + "px";
      ind.style.transform = "translateX(" + prev.x + "px)";
      ind.offsetWidth;
      ind.style.transition = "";
      requestAnimationFrame(function () { place(on, true); });
    } else place(on, false);
    nav.addEventListener("click", function (ev) {
      var a = ev.target.closest(".utab");
      if (!a) return;
      var cur = nav.querySelector(".utab.on");
      if (cur) try { sessionStorage.setItem(k, JSON.stringify({ x: cur.offsetLeft, w: cur.offsetWidth })); } catch (e) {}
      // 같은 화면 안에서 바뀌는 탭(검색 유형)은 바로 옮긴다
      if (a.hasAttribute("data-kind")) { if (cur) cur.classList.remove("on"); a.classList.add("on"); place(a, !calm); }
    });
    nav.addEventListener("scroll", function () { fades(nav); }, { passive: true });
    window.addEventListener("resize", function () { place(nav.querySelector(".utab.on"), false); fades(nav); });
    fades(nav);
  }
  window.ewmTabs = function (root) { (root || document).querySelectorAll(".utabs").forEach(setup); };
  window.ewmTabs();
})();

// 좁히기 드롭다운: 검색(초성 포함), 최근 선택 3개 위에, ↑↓ Enter Esc, 바깥 누르면 닫기
(function () {
  var CHO = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
  function cho(s) {
    var out = "";
    for (var i = 0; i < s.length; i++) {
      var c = s.charCodeAt(i);
      out += c >= 0xac00 && c <= 0xd7a3 ? CHO[Math.floor((c - 0xac00) / 588)] : s[i];
    }
    return out.toLowerCase();
  }
  function isCho(q) { return /^[ㄱ-ㅎ]+$/.test(q); }
  function recentKey(d) { return "ewm-recent:" + location.pathname + ":" + d.dataset.key; }
  function recents(d) { try { return JSON.parse(localStorage.getItem(recentKey(d)) || "[]"); } catch (e) { return []; } }

  document.querySelectorAll(".fdrop").forEach(function (d) {
    var det = d.querySelector("details");
    var input = d.querySelector(".fsearch");
    var list = d.querySelector(".flist");
    var none = d.querySelector(".fnone");
    var opts = Array.prototype.slice.call(list.querySelectorAll(".fopt"));
    // 최근 선택 3개를 '전체' 바로 아래로
    var rec = recents(d).filter(function (n) { return opts.some(function (o) { return o.dataset.name === n; }); }).slice(0, 3);
    if (rec.length) {
      var first = opts[0].parentElement;
      var head = document.createElement("li"); head.className = "fhead"; head.textContent = "최근 선택";
      var sep = document.createElement("li"); sep.className = "fsep";
      var anchor = first.nextSibling;
      list.insertBefore(head, anchor);
      rec.forEach(function (n) {
        var o = opts.filter(function (x) { return x.dataset.name === n; })[0];
        list.insertBefore(o.parentElement, anchor);
      });
      list.insertBefore(sep, anchor);
    }
    function visible() { return opts.filter(function (o) { return !o.parentElement.hidden; }); }
    function setAct(o) {
      opts.forEach(function (x) { x.classList.remove("act"); });
      if (o) { o.classList.add("act"); o.scrollIntoView({ block: "nearest" }); }
    }
    function filter() {
      var q = input.value.trim().toLowerCase();
      var qc = isCho(q);
      opts.forEach(function (o) {
        var n = o.dataset.name;
        var name = (n || "전체").toLowerCase();
        var hit = !q || name.indexOf(q) >= 0 || (qc && cho(name).indexOf(q) >= 0);
        if (q && n === "") hit = false;
        o.parentElement.hidden = !hit;
      });
      list.querySelectorAll(".fhead, .fsep").forEach(function (x) { x.hidden = !!q; });
      var v = visible();
      none.hidden = v.length > 0;
      setAct(q ? v[0] : null);
    }
    input.addEventListener("input", filter);
    det.addEventListener("toggle", function () {
      if (det.open) {
        document.querySelectorAll(".fdrop details[open]").forEach(function (o) { if (o !== det) o.open = false; });
        input.value = ""; filter();
        if (window.matchMedia("(min-width: 761px)").matches) setTimeout(function () { input.focus(); }, 30);
      }
    });
    d.addEventListener("keydown", function (ev) {
      if (!det.open) return;
      var v = visible(), i = v.indexOf(list.querySelector(".fopt.act"));
      if (ev.key === "ArrowDown") { ev.preventDefault(); setAct(v[Math.min(v.length - 1, i + 1)]); }
      else if (ev.key === "ArrowUp") { ev.preventDefault(); setAct(v[Math.max(0, i - 1)]); }
      else if (ev.key === "Enter" && i >= 0) { ev.preventDefault(); v[i].click(); }
      else if (ev.key === "Escape") { ev.preventDefault(); det.open = false; d.querySelector("summary").focus(); }
    });
    list.addEventListener("click", function (ev) {
      var o = ev.target.closest(".fopt");
      if (!o || !o.dataset.name) return;
      var r = recents(d).filter(function (n) { return n !== o.dataset.name; });
      r.unshift(o.dataset.name);
      try { localStorage.setItem(recentKey(d), JSON.stringify(r.slice(0, 3))); } catch (e) {}
    });
    // 폰 하단 시트: 어두운 배경(summary::before)을 누르면 닫기
    d.querySelector("summary").addEventListener("click", function (ev) {
      if (det.open && ev.target === ev.currentTarget && ev.offsetY < 0) { ev.preventDefault(); det.open = false; }
    });
  });
  document.addEventListener("click", function (ev) {
    document.querySelectorAll(".fdrop details[open]").forEach(function (det) {
      if (!det.querySelector(".fpop").contains(ev.target) && !det.querySelector("summary").contains(ev.target)) det.open = false;
    });
  });
})();


// 비어 있는 날짜 칸 표시
(function () {
  function mark(i) { i.classList.toggle("empty", !i.value); }
  document.querySelectorAll('input[type="date"]').forEach(function (i) {
    mark(i);
    i.addEventListener("input", function () { mark(i); });
    i.addEventListener("change", function () { mark(i); });
  });
})();

// 목록 화면 툴바 검색: 이 화면의 목록을 바로 걸러 보이고, Enter 는 통합 검색으로
(function () {
  var box = document.querySelector(".tsearch input");
  if (!box) return;
  var CHO = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
  function cho(s) { var o = ""; for (var i = 0; i < s.length; i++) { var c = s.charCodeAt(i); o += c >= 0xac00 && c <= 0xd7a3 ? CHO[Math.floor((c - 0xac00) / 588)] : s[i]; } return o; }
  var main = document.querySelector("main");
  var rows = Array.prototype.slice.call(main.querySelectorAll("ul.items > li, ul.hits > li, table tbody tr, .checklist li, .cal-ev, .item-grid > .grid-card"));
  var none = document.createElement("p");
  none.className = "tsearch-none"; none.hidden = true; none.textContent = "검색어와 일치하는 항목이 없습니다.";
  box.closest(".ftoolbar").insertAdjacentElement("afterend", none);
  box.addEventListener("input", function () {
    var q = box.value.trim().toLowerCase(), qc = /^[ㄱ-ㅎ]+$/.test(q), shown = 0;
    rows.forEach(function (r) {
      var t = r.textContent.toLowerCase();
      var hit = !q || t.indexOf(q) >= 0 || (qc && cho(t).indexOf(q) >= 0);
      r.hidden = !hit; if (hit) shown++;
    });
    none.hidden = !q || shown > 0;
  });
  box.addEventListener("keydown", function (ev) {
    if (ev.key === "Enter" && box.value.trim()) {
      ev.preventDefault();
      var h = box.getAttribute("data-href") || "/search";
      location.href = h + (h.indexOf("?") >= 0 ? "&" : "?") + "q=" + encodeURIComponent(box.value.trim());
    } else if (ev.key === "Escape") { box.value = ""; box.dispatchEvent(new Event("input")); }
  });
})();

// 문서 보기: 체크 항목을 눌러 바로 체크·해제 (원본 Markdown 의 그 줄만 바뀜)
(function () {
  if (location.pathname !== "/p/doc") return;
  var uid = new URLSearchParams(location.search).get("uid");
  if (!uid) return;
  var boxes = Array.prototype.slice.call(document.querySelectorAll(".md input[type=checkbox]"));
  if (!boxes.length) return;
  function progress() {
    var done = boxes.filter(function (b) { return b.checked; }).length;
    document.querySelectorAll("dl.props dt").forEach(function (dt) {
      if (dt.textContent.trim() === "진행" && dt.nextElementSibling) {
        dt.nextElementSibling.textContent = "체크 " + done + "/" + boxes.length + " (" + Math.floor(done * 100 / boxes.length) + "%)";
      }
    });
  }
  boxes.forEach(function (b, i) {
    b.disabled = false;
    b.classList.add("task-live", "plain");
    var li = b.closest("li");
    if (li) li.classList.toggle("task-done", b.checked);
    b.addEventListener("change", function () {
      var body = new URLSearchParams({ uid: uid, i: String(i), done: b.checked ? "1" : "0" });
      if (li) li.classList.toggle("task-done", b.checked);
      b.disabled = true;
      fetch("/a/doc-check", { method: "POST", body: body, headers: { "X-Partial": "1" } })
        .then(function (r) {
          b.disabled = false;
          if (!r.ok || r.url.indexOf("msg=") >= 0) { location.href = r.url && r.url.indexOf("/p/doc") >= 0 ? r.url : location.href; return; }
          progress();
        })
        .catch(function () { b.disabled = false; b.checked = !b.checked; if (li) li.classList.toggle("task-done", b.checked); alert("저장하지 못하였습니다. 연결을 확인하십시오."); });
    });
  });
})();

// 설정 > 선택지 관리: 버전 '+' 입력, 직접 정렬(끌기·Alt+↑↓)
(function () {
  function initBox(box) {
  box.querySelectorAll(".pv-add").forEach(function (f) {
    var input = f.querySelector(".pv-add-input");
    f.querySelector(".pv-plus").addEventListener("click", function () {
      if (f.classList.contains("open") && input.value.trim()) { f.requestSubmit ? f.requestSubmit() : f.submit(); return; }
      f.classList.add("open"); input.focus();
    });
    input.addEventListener("keydown", function (ev) { if (ev.key === "Escape") { input.value = ""; f.classList.remove("open"); } });
    input.addEventListener("blur", function () { if (!input.value.trim()) setTimeout(function () { f.classList.remove("open"); }, 150); });
  });

  if (box.getAttribute("data-sort") === "manual") (function () {
    var field = box.getAttribute("data-field");
    function order() {
      var out = [];
      box.querySelectorAll(".pv-row .chip[data-v], .choice-list .chip[data-v]").forEach(function (c) { out.push(c.getAttribute("data-v")); });
      return out;
    }
    function save() {
      var body = new URLSearchParams({ op: "order", field: field, value: order().join("\n") });
      fetch("/settings/choices", { method: "POST", body: body, headers: { "X-Partial": "1" } })
        .then(function (r) { if (!r.ok) location.reload(); })
        .catch(function () { location.reload(); });
    }
    // 끌 수 있는 것: 표의 줄(제품), 줄 안의 버전 칩, 목록의 칩
    function setup(items, getContainer) {
      var dragging = null;
      items.forEach(function (el) {
        el.setAttribute("draggable", "true");
        el.addEventListener("dragstart", function (ev) { dragging = el; el.classList.add("dragging"); ev.dataTransfer.effectAllowed = "move"; try { ev.dataTransfer.setData("text/plain", ""); } catch (e) {} ev.stopPropagation(); });
        el.addEventListener("dragend", function () { el.classList.remove("dragging"); items.forEach(function (x) { x.classList.remove("drop-before"); }); dragging = null; });
        el.addEventListener("dragover", function (ev) {
          if (!dragging || dragging === el || getContainer(dragging) !== getContainer(el)) return;
          ev.preventDefault(); ev.stopPropagation();
          items.forEach(function (x) { x.classList.toggle("drop-before", x === el); });
        });
        el.addEventListener("drop", function (ev) {
          if (!dragging || dragging === el || getContainer(dragging) !== getContainer(el)) return;
          ev.preventDefault(); ev.stopPropagation();
          var r = el.getBoundingClientRect();
          var after = el.classList.contains("pv-row") ? ev.clientY > r.top + r.height / 2 : ev.clientX > r.left + r.width / 2;
          el.parentNode.insertBefore(dragging, after ? el.nextSibling : el);
          el.classList.remove("drop-before");
          save();
        });
      });
    }
    var rows = Array.prototype.slice.call(box.querySelectorAll(".pv-row"));
    setup(rows, function (el) { return el.parentNode; });
    box.querySelectorAll(".pv-vers").forEach(function (vers) {
      setup(Array.prototype.slice.call(vers.querySelectorAll(":scope > .chip-form")), function (el) { return el.parentNode; });
    });
    var list = box.querySelector(".choice-list");
    if (list) setup(Array.prototype.slice.call(list.querySelectorAll(":scope > .chip-form")), function (el) { return el.parentNode; });

    // 키보드: 줄 또는 칩에 초점을 두고 Alt+↑/↓ (칩은 Alt+←/→ 도)
    box.addEventListener("keydown", function (ev) {
      if (!ev.altKey) return;
      var t = ev.target.closest(".pv-row, .chip-form");
      if (ev.target.classList.contains("chip")) t = ev.target.closest(".chip-form");
      if (!t || !box.contains(t)) return;
      var up = ev.key === "ArrowUp" || ev.key === "ArrowLeft", down = ev.key === "ArrowDown" || ev.key === "ArrowRight";
      if (!up && !down) return;
      var sib = up ? t.previousElementSibling : t.nextElementSibling;
      while (sib && !sib.matches(t.classList.contains("pv-row") ? ".pv-row" : ".chip-form")) sib = up ? sib.previousElementSibling : sib.nextElementSibling;
      if (!sib) return;
      ev.preventDefault();
      t.parentNode.insertBefore(t, up ? sib : sib.nextSibling);
      (t.classList.contains("pv-row") ? t : t.querySelector(".chip")).focus();
      save();
    });
  })();
  }
  document.querySelectorAll(".choice-admin").forEach(initBox);

  // 정렬 방식·추가·삭제·기본값 복원: 페이지를 다시 불러오지 않고 그 카드만 바꾼다
  document.addEventListener("submit", function (ev) {
    var form = ev.target, box = form.closest && form.closest(".choice-admin");
    if (!box || ev.defaultPrevented) return;
    ev.preventDefault();
    var fd = new FormData(form);
    var sub = ev.submitter;
    if (sub && sub.name && !fd.has(sub.name)) fd.append(sub.name, sub.value);
    var focusSel = form.classList.contains("pv-new") ? ".pv-new input[name=product]"
      : form.classList.contains("inline-add") ? ".inline-add input[name=value]"
      : form.classList.contains("pv-add") ? '.pv-row[data-product="' + CSS.escape(form.querySelector("[name=product]").value) + '"] .pv-plus'
      : null;
    var btns = form.querySelectorAll("button");
    btns.forEach(function (b) { b.disabled = true; });
    fetch(form.action, { method: "POST", body: new URLSearchParams(fd), headers: { "X-Fragment": "choices" } })
      .then(function (r) { if (!r.ok) throw new Error(); return r.text(); })
      .then(function (html) {
        var doc = new DOMParser().parseFromString(html, "text/html");
        var fresh = doc.getElementById(box.id);
        if (!fresh) throw new Error();
        // 카드를 바꿔 끼울 때 펼침 애니메이션이 다시 돌면 높이가 0에서 커지며 화면이 움직이므로 끈다
        fresh.classList.add("no-anim");
        fresh.open = box.open;
        var keepY = window.scrollY;
        box.replaceWith(fresh);
        window.scrollTo(0, keepY);
        requestAnimationFrame(function () { requestAnimationFrame(function () { fresh.classList.remove("no-anim"); }); });
        initBox(fresh);
        var note = doc.querySelector(".choice-msg");
        fresh.querySelectorAll(".choice-msg").forEach(function (n) { n.remove(); });
        if (note && note.classList.contains("tone-critical")) fresh.querySelector(".fgroup-body").prepend(note);
        if (focusSel) { var f = fresh.querySelector(focusSel); if (f) f.focus({ preventScroll: true }); }
        else if (sub && sub.classList.contains("seg")) { var s = fresh.querySelector('.choice-sort button[value="' + sub.value + '"]'); if (s) s.focus({ preventScroll: true }); }
      })
      .catch(function () {
        btns.forEach(function (b) { b.disabled = false; });
        var n = box.querySelector(".choice-msg") || document.createElement("p");
        n.className = "choice-msg notice tone-critical";
        n.textContent = "저장하지 못하였습니다. 연결을 확인하십시오.";
        box.querySelector(".fgroup-body").prepend(n);
      });
  });
})();

// 할 일 추가·체크: 페이지를 다시 불러오지 않고 바뀐 부분만 그 자리에서 바꾼다.
// 스크롤·포커스는 그대로. 다른 화면으로 가는 결과면 그때만 이동한다. JS 가 없으면 원래 form 동작.
(function () {
  var INPLACE = ["/a/todo-add", "/a/todo-toggle"];
  function inplace(form) {
    try { return INPLACE.indexOf(new URL(form.action, location.href).pathname) >= 0; } catch (e) { return false; }
  }
  // main 의 자식 중 받은 HTML 이 같은 것은 그대로 두고(입력값·이벤트 유지), 바뀐 것만 새것으로
  function swapMain(doc) {
    var main = document.querySelector("main"), fresh = doc.querySelector("main");
    if (!main || !fresh) return false;
    var old = Array.prototype.slice.call(main.children), used = 0, out = [];
    Array.prototype.slice.call(fresh.children).forEach(function (n) {
      var html = n.outerHTML, hit = -1;
      for (var k = used; k < old.length; k++) if (old[k].__src === html) { hit = k; break; }
      if (hit >= 0) { out.push(old[hit]); used = hit + 1; }
      else { var m = document.importNode(n, true); m.__src = html; out.push(m); }
    });
    old.forEach(function (o) { if (out.indexOf(o) < 0) o.remove(); });
    out.forEach(function (n) { main.appendChild(n); });
    if (window.ewmCombo) window.ewmCombo(main);
    if (window.ewmTabs) window.ewmTabs(main);
    if (window.ewmPicker) window.ewmPicker(main);
    if (doc.title) document.title = doc.title;
    return true;
  }

  document.addEventListener("submit", function (ev) {
    var form = ev.target;
    if (ev.defaultPrevented || !inplace(form) || !window.fetch || !window.DOMParser) return;
    ev.preventDefault();
    var fd = new FormData(form), sub = ev.submitter;
    if (sub && sub.name && !fd.has(sub.name)) fd.append(sub.name, sub.value);
    var btns = form.querySelectorAll("button");
    btns.forEach(function (b) { b.disabled = true; });
    var li = form.closest("li.check");
    if (li) li.classList.add("is-busy");
    var focusName = document.activeElement && form.contains(document.activeElement) && document.activeElement.name;
    var isAdd = form.querySelector('input[name="text"]') && !li;
    fetch(form.action, { method: "POST", body: new URLSearchParams(fd), headers: { "X-Inplace": "1" } })
      .then(function (r) { return r.text().then(function (t) { return { r: r, t: t }; }); })
      .then(function (x) {
        var u = new URL(x.r.url);
        if (x.r.redirected && u.pathname !== location.pathname) { location.href = x.r.url; return; }
        var doc = new DOMParser().parseFromString(x.t, "text/html");
        var keepY = window.scrollY;
        if (!swapMain(doc)) { location.href = x.r.url; return; }
        if (x.r.redirected) {
          // 주소의 안내 문구(msg)는 화면에만 보이고 주소에는 남기지 않는다
          u.searchParams.delete("msg");
          history.replaceState(null, "", u.pathname + u.search + u.hash);
        }
        window.scrollTo(0, keepY);
        btns.forEach(function (b) { b.disabled = false; });
        if (li) li.classList.remove("is-busy");
        var nf = null;
        document.querySelectorAll("main form").forEach(function (f) { if (!nf && f.action === form.action && f.querySelector('input[name="text"]')) nf = f; });
        if (isAdd && x.r.redirected && nf) {
          // 추가가 끝났으면 칸을 비우고, 이어서 입력할 수 있게 커서를 둔다
          nf.reset();
          var t = nf.querySelector('input[name="text"]');
          if (t) t.focus({ preventScroll: true });
        } else if (focusName && nf) {
          var e = nf.querySelector('[name="' + focusName + '"]');
          if (e) e.focus({ preventScroll: true });
        }
      })
      .catch(function () {
        btns.forEach(function (b) { b.disabled = false; });
        if (li) li.classList.remove("is-busy");
        alert("저장하지 못하였습니다. 연결을 확인하십시오.");
      });
  });
})();

// 작업 문서 작성·수정: 작업 계획서/작업 진행 내용 작성 방식 전환, 작업 진행 내용에 [현재 시간] (Alt+T)
(function () {
  var PLAN = ["사전 작업", "작업 내용", "확인 및 점검", "작업 전", "작업 중", "작업 후"];
  function title(d) { var t = d.querySelector(":scope > summary .fgroup-title"); return t ? t.textContent.trim() : ""; }
  function isPlan(d) { var t = title(d); return PLAN.some(function (p) { return t === p || t.indexOf(p + " ") === 0; }); }
  function isLog(d) { return title(d).indexOf("작업 진행 내용") === 0; }
  function areas(form, test) {
    var out = [];
    form.querySelectorAll("details.fgroup").forEach(function (d) { if (test(d)) d.querySelectorAll("textarea").forEach(function (t) { out.push(t); }); });
    return out;
  }
  function toChecklist(text) {
    return text.split("\n").map(function (l) {
      if (!l.trim() || /^\s/.test(l) || /^[-*+] \[[ xX]\]/.test(l)) return l;
      var m = l.match(/^(?:[-*+]|\d+[.)])\s+(.*)$/);
      return "- [ ] " + (m ? m[1] : l.trim());
    }).join("\n");
  }
  function toMemo(text) { return text.split("\n").map(function (l) { return l.replace(/^([-*+]) \[[ xX]\] /, "$1 "); }).join("\n"); }
  function convert(list, fmt) {
    list.forEach(function (t) {
      var v = fmt === "checklist" ? toChecklist(t.value) : toMemo(t.value);
      if (v !== t.value) { t.value = v; t.dispatchEvent(new Event("input", { bubbles: true })); }
    });
  }
  function pad(n) { return String(n).padStart(2, "0"); }
  function stamp(form) {
    var d = new Date(), today = d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
    var wd = form.querySelector('[name="prop_work_date"]');
    var hm = pad(d.getHours()) + ":" + pad(d.getMinutes());
    var sel = form.querySelector('[name="prop_log_format"]');
    var lead = sel && sel.value === "checklist" ? "- [ ] " : "- ";
    return lead + (wd && wd.value && wd.value !== today ? today + " " : "") + hm + " ";
  }
  function insertTime(t) {
    var form = t.form, v = t.value, s = t.selectionStart, e = t.selectionEnd;
    var lineStart = v.lastIndexOf("\n", s - 1) + 1;
    var before = v.slice(lineStart, s);
    var text = stamp(form);
    if (before.trim()) text = "\n" + text; // 줄 중간이면 새 줄에
    else { s = lineStart; }                // 빈 줄이면 그 줄 맨 앞에
    t.focus();
    t.setRangeText(text, s, Math.max(s, e), "end");
    t.dispatchEvent(new Event("input", { bubbles: true }));
  }
  var CLOCK = '<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/></svg>';
  document.querySelectorAll("form.form").forEach(function (form) {
    var planSel = form.querySelector('[name="prop_plan_format"]');
    if (planSel) planSel.addEventListener("change", function () { convert(areas(form, isPlan), planSel.value); });
    var logSel = form.querySelector('[name="prop_log_format"]');
    if (logSel) logSel.addEventListener("change", function () { convert(areas(form, isLog), logSel.value); });
    areas(form, isLog).forEach(function (t) {
      var b = document.createElement("button");
      b.type = "button";
      b.className = "btn plain time-btn";
      b.title = "현재 시간 입력 (Alt+T)";
      b.innerHTML = CLOCK + "<span>현재 시간</span>";
      b.addEventListener("mousedown", function (ev) { ev.preventDefault(); }); // 입력 칸의 커서를 잃지 않게
      b.addEventListener("click", function () { insertTime(t); });
      t.insertAdjacentElement("afterend", b);
      t.addEventListener("keydown", function (ev) {
        if (ev.isComposing || ev.keyCode === 229) return;
        if (ev.altKey && !ev.ctrlKey && !ev.metaKey && (ev.code === "KeyT" || ev.key === "t" || ev.key === "T" || ev.key === "†")) { ev.preventDefault(); insertTime(t); }
      });
    });
  });
})();

// 날짜·시간 고르기 (PC): 브라우저 기본 달력·시계 대신 앱 모양의 작은 창.
// 값 형식은 그대로 YYYY-MM-DD / HH:MM. 숫자를 바로 입력해도 된다. 터치 기기는 기본 고르기를 쓴다.
(function () {
  if (window.matchMedia && window.matchMedia("(pointer: coarse)").matches) return;
  var WD = ["일", "월", "화", "수", "목", "금", "토"];
  var CAL = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 3.5v3M17 3.5v3M4.5 9.5h15M6 5h12a1.5 1.5 0 0 1 1.5 1.5V19A1.5 1.5 0 0 1 18 20.5H6A1.5 1.5 0 0 1 4.5 19V6.5A1.5 1.5 0 0 1 6 5z"/></svg>';
  var CLK = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3.5a8.5 8.5 0 1 0 0 17 8.5 8.5 0 0 0 0-17zM12 7.5V12l3 2"/></svg>';
  var pop = null, inp = null, view = null, hi = null;

  function pad(n) { return String(n).padStart(2, "0"); }
  function ymd(d) { return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate()); }
  function today() { var d = new Date(); return new Date(d.getFullYear(), d.getMonth(), d.getDate()); }
  function parseDate(s) {
    s = (s || "").trim();
    var m = /^(\d{4})[-./] ?(\d{1,2})[-./] ?(\d{1,2})\.?$/.exec(s) || /^(\d{4})(\d{2})(\d{2})$/.exec(s);
    if (!m) return null;
    var d = new Date(+m[1], +m[2] - 1, +m[3]);
    return d.getMonth() === +m[2] - 1 && d.getDate() === +m[3] ? d : null;
  }
  function parseTime(s) {
    s = (s || "").trim();
    var m = /^(\d{1,2}):?(\d{2})$/.exec(s);
    if (!m) return null;
    var h = +m[1], mi = +m[2];
    return h < 24 && mi < 60 ? { h: h, m: mi } : null;
  }
  function hm(t) { return pad(t.h) + ":" + pad(t.m); }
  function kind(i) { return i.getAttribute("data-picker"); }

  function set(v) {
    if (inp.value === v) return;
    inp.value = v;
    inp.dispatchEvent(new Event("input", { bubbles: true }));
    inp.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; }
  function btn(cls, text, fn, label) {
    var b = el("button", cls, text); b.type = "button"; b.tabIndex = -1;
    if (label) b.setAttribute("aria-label", label);
    b.addEventListener("click", function (ev) { ev.preventDefault(); fn(); });
    return b;
  }

  function place() {
    if (!pop || !inp) return;
    var r = inp.getBoundingClientRect(), ph = pop.offsetHeight, pw = pop.offsetWidth;
    var top = r.bottom + 6;
    if (top + ph > window.innerHeight - 8 && r.top - ph - 6 > 8) top = r.top - ph - 6;
    var left = Math.min(r.left, window.innerWidth - pw - 8);
    pop.style.top = (top + window.scrollY) + "px";
    pop.style.left = (Math.max(8, left) + window.scrollX) + "px";
  }

  function drawDate() {
    pop.textContent = "";
    var head = el("div", "dp-head");
    head.appendChild(btn("dp-nav", "‹", function () { move(0, -1); }, "이전 달"));
    head.appendChild(el("div", "dp-title", view.getFullYear() + "년 " + (view.getMonth() + 1) + "월"));
    head.appendChild(btn("dp-nav", "›", function () { move(0, 1); }, "다음 달"));
    pop.appendChild(head);
    var grid = el("div", "dp-grid");
    grid.setAttribute("role", "grid");
    WD.forEach(function (w, i) { grid.appendChild(el("span", "dp-wd" + (i === 0 ? " sun" : i === 6 ? " sat" : ""), w)); });
    var first = new Date(view.getFullYear(), view.getMonth(), 1);
    var start = new Date(first.getFullYear(), first.getMonth(), 1 - first.getDay());
    var sel = ymd(parseDate(inp.value) || new Date(0)), now = ymd(today()), h = ymd(hi);
    for (var k = 0; k < 42; k++) {
      var d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + k), v = ymd(d);
      var c = "dp-day" + (d.getMonth() !== view.getMonth() ? " out" : "") + (v === now ? " today" : "") + (v === sel ? " sel" : "") + (v === h ? " hi" : "") + (d.getDay() === 0 ? " sun" : d.getDay() === 6 ? " sat" : "");
      var b = btn(c, String(d.getDate()), pick.bind(null, v), d.getFullYear() + "년 " + (d.getMonth() + 1) + "월 " + d.getDate() + "일");
      b.setAttribute("data-date", v);
      if (v === sel) b.setAttribute("aria-selected", "true");
      grid.appendChild(b);
    }
    pop.appendChild(grid);
    var foot = el("div", "dp-foot");
    foot.appendChild(btn("dp-link", "지우기", function () { set(""); close(); }));
    foot.appendChild(btn("dp-link strong", "오늘", function () { pick(ymd(today())); }));
    pop.appendChild(foot);
  }
  function pick(v) { set(v); close(); }
  function move(days, months) {
    if (months) { hi = new Date(hi.getFullYear(), hi.getMonth() + months, Math.min(hi.getDate(), 28)); }
    else hi = new Date(hi.getFullYear(), hi.getMonth(), hi.getDate() + days);
    view = new Date(hi.getFullYear(), hi.getMonth(), 1);
    drawDate();
  }

  function drawTime() {
    pop.textContent = "";
    var t = parseTime(inp.value);
    var cols = el("div", "tp-cols");
    function col(label, items, on, fn) {
      var c = el("div", "tp-col");
      c.setAttribute("aria-label", label);
      items.forEach(function (it) {
        var b = btn("tp-item" + (it[0] === on ? " sel" : ""), it[1], function () { fn(it[0]); });
        c.appendChild(b);
      });
      cols.appendChild(c);
      return c;
    }
    var base = t || (function () { var d = new Date(); return { h: d.getHours(), m: Math.floor(d.getMinutes() / 5) * 5 }; })();
    function upd(h, m) { set(hm({ h: h, m: m })); drawTime(); }
    var pm = base.h >= 12, h12 = base.h % 12 || 12;
    col("오전/오후", [[0, "오전"], [1, "오후"]], t ? (pm ? 1 : 0) : -1, function (v) { upd(base.h % 12 + (v ? 12 : 0), base.m); });
    var hours = []; for (var i = 1; i <= 12; i++) hours.push([i, String(i)]);
    col("시", hours, t ? h12 : -1, function (v) { upd((v % 12) + (pm ? 12 : 0), base.m); });
    var mins = []; for (var j = 0; j < 60; j += 5) mins.push([j, pad(j)]);
    if (t && t.m % 5) { mins.push([t.m, pad(t.m)]); mins.sort(function (a, b) { return a[0] - b[0]; }); }
    col("분", mins, t ? t.m : -1, function (v) { upd(base.h, v); });
    pop.appendChild(cols);
    var foot = el("div", "dp-foot");
    foot.appendChild(btn("dp-link", "지우기", function () { set(""); close(); }));
    foot.appendChild(btn("dp-link", "지금", function () { var d = new Date(); set(hm({ h: d.getHours(), m: d.getMinutes() })); drawTime(); }));
    foot.appendChild(btn("dp-link strong", "확인", close));
    pop.appendChild(foot);
    pop.querySelectorAll(".tp-col").forEach(function (c) {
      var s = c.querySelector(".sel");
      if (s) c.scrollTop = s.offsetTop - c.offsetTop - c.clientHeight / 2 + s.offsetHeight / 2;
    });
  }

  function open(i) {
    if (inp === i && pop) return;
    close();
    inp = i;
    pop = el("div", "dp-pop " + (kind(i) === "time" ? "tp" : "dp"));
    pop.setAttribute("role", "dialog");
    pop.setAttribute("aria-label", kind(i) === "time" ? "시간 고르기" : "날짜 고르기");
    pop.addEventListener("mousedown", function (ev) { ev.preventDefault(); });
    document.body.appendChild(pop);
    if (kind(i) === "time") drawTime();
    else { hi = parseDate(i.value) || today(); view = new Date(hi.getFullYear(), hi.getMonth(), 1); drawDate(); }
    i.setAttribute("aria-expanded", "true");
    place();
  }
  function close() {
    if (pop) pop.remove();
    if (inp) inp.setAttribute("aria-expanded", "false");
    pop = null; inp = null;
  }

  function normalize(i) {
    var v = i.value.trim();
    if (!v) return;
    var out = kind(i) === "time" ? (parseTime(v) && hm(parseTime(v))) : (parseDate(v) && ymd(parseDate(v)));
    if (out && out !== i.value) { var keep = inp; inp = i; set(out); inp = keep; }
  }

  function upgrade(i) {
    if (i.getAttribute("data-picker")) return;
    var k = i.type;
    i.setAttribute("data-picker", k);
    i.type = "text";
    i.classList.add("dp-input");
    i.setAttribute("inputmode", "numeric");
    i.setAttribute("autocomplete", "off");
    i.setAttribute("spellcheck", "false");
    i.setAttribute("aria-haspopup", "dialog");
    i.setAttribute("aria-expanded", "false");
    if (!i.placeholder) i.placeholder = k === "time" ? "HH:MM" : "YYYY-MM-DD";
    i.setAttribute("pattern", k === "time" ? "\\d{2}:\\d{2}" : "\\d{4}-\\d{2}-\\d{2}");
    i.title = k === "time" ? "예: 08:30 또는 0830" : "예: 2026-12-18 또는 20261218";
    var wrap = el("span", "dp-wrap");
    i.parentNode.insertBefore(wrap, i);
    wrap.appendChild(i);
    var b = btn("dp-btn", null, function () { if (inp === i) close(); else { i.focus(); open(i); } }, k === "time" ? "시간 고르기" : "날짜 고르기");
    b.innerHTML = k === "time" ? CLK : CAL;
    b.addEventListener("mousedown", function (ev) { ev.preventDefault(); });
    wrap.appendChild(b);
    i.addEventListener("click", function () { open(i); });
    i.addEventListener("blur", function () { normalize(i); if (inp === i) close(); });
    i.addEventListener("input", function () {
      if (inp !== i || !pop) return;
      if (k === "time") { if (parseTime(i.value)) drawTime(); return; }
      var d = parseDate(i.value);
      if (d) { hi = d; view = new Date(d.getFullYear(), d.getMonth(), 1); drawDate(); }
    });
    i.addEventListener("keydown", function (ev) {
      if (ev.isComposing) return;
      var on = inp === i && pop;
      if (ev.key === "Escape" && on) { ev.preventDefault(); ev.stopPropagation(); close(); return; }
      if (!on) {
        if (ev.key === "ArrowDown" && (ev.altKey || !i.value)) { ev.preventDefault(); open(i); }
        else if (ev.key === "Enter") normalize(i);
        return;
      }
      if (k === "time") {
        if (ev.key === "Enter") { ev.preventDefault(); normalize(i); close(); }
        else if (ev.key === "ArrowUp" || ev.key === "ArrowDown") {
          ev.preventDefault();
          var t = parseTime(i.value) || { h: new Date().getHours(), m: 0 };
          var mins = (t.h * 60 + t.m + (ev.key === "ArrowUp" ? 5 : -5) + 1440) % 1440;
          set(hm({ h: Math.floor(mins / 60), m: mins % 60 })); drawTime();
        }
        return;
      }
      var step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[ev.key];
      if (step) { ev.preventDefault(); move(step, 0); }
      else if (ev.key === "PageUp" || ev.key === "PageDown") { ev.preventDefault(); move(0, ev.key === "PageUp" ? -1 : 1); }
      else if (ev.key === "Enter") { ev.preventDefault(); pick(ymd(hi)); }
    });
  }

  document.addEventListener("mousedown", function (ev) {
    if (!pop) return;
    if (pop.contains(ev.target) || (inp && inp.parentNode.contains(ev.target))) return;
    close();
  }, true);
  window.addEventListener("resize", place);
  window.addEventListener("scroll", place, true);

  window.ewmPicker = function (root) {
    (root || document).querySelectorAll('input[type="date"], input[type="time"]').forEach(upgrade);
  };
  window.ewmPicker(document);
})();
