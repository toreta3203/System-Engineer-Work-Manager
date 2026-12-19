// 기술 문서 상태: 목록의 상태 거르기(작성 중/완료), 상태 없는 예전 문서는 '완료'.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  try {
    var chips = Array.prototype.map.call(document.querySelectorAll("main a"), function (a) { return a.textContent.replace(/\s+/g, ""); });
    t("상태 칩: 작성 중 1 · 완료 1", chips.indexOf("작성중1") >= 0 && chips.indexOf("완료1") >= 0, chips.filter(function (c) { return /작성 중|완료/.test(c); }).join(","));
    var rows = Array.prototype.slice.call(document.querySelectorAll("main a[href^='/p/doc?uid=']"));
    function badge(title) {
      var a = rows.filter(function (r) { return r.textContent.indexOf(title) >= 0; })[0];
      return a ? a.textContent : "";
    }
    t("새 문서는 '작성 중' 표시", /작성 중/.test(badge("상태 시험")), badge("상태 시험"));
    t("상태 없는 예전 문서는 '완료' 표시", /완료/.test(badge("시험")) && badge("시험") !== badge("상태 시험") || rows.some(function (r) { return r.textContent.indexOf("상태 시험") < 0 && /완료/.test(r.textContent); }));
    fetch("/p/docs?status=" + encodeURIComponent("작성 중")).then(function (r) { return r.text(); }).then(function (h) {
      var d = new DOMParser().parseFromString(h, "text/html");
      var n = d.querySelectorAll("main a[href^='/p/doc?uid=']").length;
      t("작성 중으로 거르면 1개", n === 1, String(n));
      return fetch("/a/doc-new").then(function (r) { return r.text(); });
    }).then(function (h) {
      var d = new DOMParser().parseFromString(h, "text/html");
      var sel = d.querySelector("select[name=prop_status]");
      var opts = sel ? Array.prototype.map.call(sel.options, function (o) { return o.value; }).join(",") : "";
      t("작성 화면: 상태 기본 '작성 중', 선택지 작성 중·완료", sel && sel.value === "작성 중" && opts === "작성 중,완료", opts);
      window.__uitest = R;
    }).catch(function (e) { t("예외", false, String(e)); window.__uitest = R; });
  } catch (e) { t("예외", false, String(e)); window.__uitest = R; }
})();
