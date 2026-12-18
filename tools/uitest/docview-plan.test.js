// 작업 문서 보기: 사전 작업·작업 내용·확인 및 점검은 '작업 계획서' 묶음 안, 체크 항목은 그대로 동작.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function title(d) { return d.querySelector(":scope > summary h2").textContent.trim(); }
  try {
    var p = document.querySelector("details.dsec.dplan");
    t("작업 계획서 묶음이 있음", p && title(p) === "작업 계획서");
    var subs = Array.prototype.map.call(p.querySelectorAll(":scope > .dsec-body > details.dsub"), title);
    t("안에 사전 작업·작업 내용·확인 및 점검", subs.join(",") === "사전 작업,작업 내용,확인 및 점검", subs.join(","));
    var top = Array.prototype.map.call(document.querySelectorAll(".md > details.dsec"), title);
    t("작업 진행 내용·특이 사항은 바깥", top.indexOf("작업 진행 내용") > top.indexOf("작업 계획서") && top.indexOf("특이 사항") >= 0 && top.indexOf("사전 작업") < 0, top.join(","));
    t("안쪽은 테두리 없는 옅은 면", getComputedStyle(p.querySelector("details.dsub")).borderTopWidth === "0px");
    var boxes = document.querySelectorAll(".md input[type=checkbox]");
    var inPlan = p.querySelectorAll("input[type=checkbox].task-live");
    t("체크 항목이 계획서 안에서 눌림", inPlan.length >= 3 && !inPlan[0].disabled, inPlan.length + "/" + boxes.length);
    var b = inPlan[1];
    b.click();
    var t0 = Date.now();
    (function wait() {
      if (!b.disabled || Date.now() - t0 > 5000) {
        var prog = Array.prototype.filter.call(document.querySelectorAll("dl.props dt"), function (dt) { return dt.textContent.trim() === "진행"; })[0];
        var txt = prog ? prog.nextElementSibling.textContent : "";
        t("체크하면 진행 n/m 갱신", b.checked && /^체크 1\//.test(txt), txt);
        fetch(location.href).then(function (r) { return r.text(); }).then(function (h) {
          var d = new DOMParser().parseFromString(h, "text/html");
          var bs = d.querySelectorAll(".md input[type=checkbox]");
          var idx = Array.prototype.indexOf.call(boxes, b);
          t("원본에 그 항목만 체크 저장", bs[idx] && bs[idx].checked && Array.prototype.filter.call(bs, function (x) { return x.checked; }).length === 1);
          window.__uitest = R;
        });
        return;
      }
      setTimeout(wait, 50);
    })();
  } catch (e) { t("예외", false, String(e)); window.__uitest = R; }
})();
