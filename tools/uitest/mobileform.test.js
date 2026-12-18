// 폰 너비(390): 작업일·시간 칸은 짧게, 저장 버튼 줄은 아래에 고정.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  try {
    var wd = document.querySelector('[name="prop_work_date"]');
    var box = wd.closest(".dp-wrap") || wd;
    var w = box.getBoundingClientRect().width, fw = wd.closest(".field").getBoundingClientRect().width;
    t("작업일 칸 폭이 짧음 (≤ 180px)", w <= 180 && w >= 150, w + " / 칸 줄 " + fw);
    t("작업일 글자 16px (확대 방지)", getComputedStyle(wd).fontSize === "16px", getComputedStyle(wd).fontSize);
    // 아이폰(손가락)에서는 기본 날짜 칸을 쓴다: 그 모양도 확인
    var f = document.createElement("label"); f.className = "field";
    var n = document.createElement("input"); n.type = "date"; n.value = "2026-12-18"; f.appendChild(n);
    var tm = document.createElement("input"); tm.type = "time"; tm.value = "09:30"; f.appendChild(tm);
    document.querySelector("form.form").appendChild(f);
    var nw = n.getBoundingClientRect().width, tw = tm.getBoundingClientRect().width;
    t("기본 날짜 칸도 짧음 (아이폰)", nw <= 180 && nw >= 150, String(nw));
    t("기본 시간 칸도 짧음", tw <= 140 && tw >= 110, String(tw));
    t("기본 날짜 칸 높이 유지", n.getBoundingClientRect().height >= 40, String(n.getBoundingClientRect().height));
    f.remove();
    var bar = document.querySelector(".form-actions");
    t("버튼 줄 아래 고정", getComputedStyle(bar).position === "sticky");
    var stay = bar.querySelector("button[data-stay]");
    t("[저장 후 계속 작성] 보임", stay && stay.getBoundingClientRect().width > 60 && stay.getBoundingClientRect().height >= 36);
    var r = stay.getBoundingClientRect();
    t("버튼이 화면 밖으로 넘치지 않음", r.right <= window.innerWidth + 1, r.right + " / " + window.innerWidth);
    var btns = Array.prototype.slice.call(bar.querySelectorAll(".btn"));
    function by(txt) { return btns.filter(function (x) { return x.textContent.trim() === txt; })[0]; }
    var c = by("취소"), sv = by("바로 저장"), sy = by("저장 후 계속 작성"), ai = by("AI 정리 요청");
    var rc = c.getBoundingClientRect(), rs = sv.getBoundingClientRect(), ry = sy.getBoundingClientRect(), ra = ai.getBoundingClientRect();
    t("세 버튼이 한 줄 (취소·바로 저장·저장 후 계속 작성)", Math.abs(rc.top - rs.top) < 1 && Math.abs(rs.top - ry.top) < 1 && rc.left < rs.left && rs.left < ry.left, [rc.top, rs.top, ry.top].join(","));
    t("세 버튼 폭이 같음", Math.abs(rc.width - rs.width) < 1 && Math.abs(rs.width - ry.width) < 1, [rc.width, rs.width, ry.width].join(","));
    t("세 버튼을 합치면 AI 정리 요청 폭", Math.abs(rc.left - ra.left) < 1 && Math.abs(ry.right - ra.right) < 1 && ra.top > ry.top, [rc.left, ry.right, ra.left, ra.right].join(","));
    t("버튼 글자가 잘리지 않음", [c, sv, sy].every(function (x) { return x.scrollWidth <= x.clientWidth + 1; }), [c, sv, sy].map(function (x) { return x.scrollWidth + "/" + x.clientWidth; }).join(" "));
  } catch (e) {
    t("예외", false, String(e));
  }
  window.__uitest = R;
})();
