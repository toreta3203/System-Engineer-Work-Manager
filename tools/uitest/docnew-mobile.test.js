// 폰: 기술 문서 작성(저장 후 계속 작성 없음) — 취소·바로 저장 1/2 씩, AI 정리 요청은 아래 한 줄.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  try {
    var bar = document.querySelector("form.form .form-actions");
    var btns = Array.prototype.slice.call(bar.querySelectorAll(".btn"));
    function by(txt) { return btns.filter(function (x) { return x.textContent.trim() === txt; })[0]; }
    var c = by("취소").getBoundingClientRect(), s = by("바로 저장").getBoundingClientRect(), a = by("AI 정리 요청").getBoundingClientRect();
    t("취소·바로 저장 한 줄, 같은 폭", Math.abs(c.top - s.top) < 1 && Math.abs(c.width - s.width) < 1 && c.left < s.left, [c.width, s.width].join(","));
    t("합치면 AI 정리 요청 폭, AI 는 아래", Math.abs(c.left - a.left) < 1 && Math.abs(s.right - a.right) < 1 && a.top > s.top);
  } catch (e) { t("예외", false, String(e)); }
  window.__uitest = R;
})();
