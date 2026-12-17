// 작업 문서 작성 (/a/work-new): 고객사를 고르면 프로젝트명 자동완성에 그 고객사의 프로젝트만 보이는지.
// run.sh 가 시험용 서버에 KCB|차세대 구축, 우리은행|망분리, 미지정 프로젝트 하나를 미리 등록한다.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function type(inp, v) { inp.focus(); inp.value = v; inp.dispatchEvent(new Event("input", { bubbles: true })); }
  try {
    var cust = document.querySelector('input[name="prop_customer"]');
    var proj = document.querySelector('input[name="prop_project"]');
    var list = document.getElementById(proj.getAttribute("data-choices"));
    function vis() { return Array.prototype.filter.call(list.querySelectorAll("li[data-v]"), function (o) { return !o.hidden; }).map(function (o) { return o.getAttribute("data-v"); }); }
    t("프로젝트명 칸은 고객사에 딸림", proj.getAttribute("data-depends") === "prop_customer");

    type(cust, ""); proj.focus(); proj.dispatchEvent(new Event("focus"));
    var all = vis();
    t("고객사 없음 → 모든 프로젝트", all.indexOf("차세대 구축") >= 0 && all.indexOf("망분리") >= 0 && all.indexOf("공통 점검") >= 0, all.join(","));
    var sub = list.querySelector('li[data-v="차세대 구축"] .combo-sub');
    t("고객사 없음 → 고객사 이름 작게 표시", sub && sub.textContent === "KCB" && getComputedStyle(sub).display !== "none");

    type(cust, "KCB"); proj.focus(); type(proj, "");
    var k = vis();
    t("KCB → KCB 프로젝트만", k.length === 1 && k[0] === "차세대 구축", k.join(","));
    t("고객사로 걸렀을 때 보조 이름 숨김", getComputedStyle(sub).display === "none");

    type(proj, "직접 입력한 값");
    type(cust, "우리은행"); proj.focus(); proj.dispatchEvent(new Event("focus"));
    t("고객사를 바꿔도 입력한 값은 그대로", proj.value === "직접 입력한 값");
    type(proj, "");
    var w = vis();
    t("우리은행 → 망분리만", w.length === 1 && w[0] === "망분리", w.join(","));

    type(cust, "kcb"); type(proj, "차세");
    var ev = new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true });
    var first = list.querySelector('li[data-v="차세대 구축"]');
    first.focus(); first.dispatchEvent(ev);
    t("대소문자 무시 + Enter 로 고름", proj.value === "차세대 구축", proj.value);
  } catch (e) {
    t("예외", false, String(e));
  }
  window.__uitest = R;
})();
