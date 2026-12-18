// 폰 아래 탭: 작업 문서 포함, 375px 에서 이름이 한 줄로 들어감, 현재 화면 표시.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  try {
    var tabs = Array.prototype.slice.call(document.querySelectorAll("nav.tabs a.tab"));
    var names = tabs.map(function (a) { return a.textContent.trim(); });
    t("아래 탭에 작업 문서", names.indexOf("작업 문서") >= 0, names.join(","));
    t("더보기는 맨 끝", names[names.length - 1] === "더보기", names.join(","));
    var wd = tabs.filter(function (a) { return a.textContent.trim() === "작업 문서"; })[0];
    t("작업 문서 탭이 현재 화면으로 표시", wd && wd.classList.contains("on") && getComputedStyle(wd).color === getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || (wd && wd.classList.contains("on")));
    t("작업 문서 탭 아이콘", wd && wd.querySelector("svg"));
    var bad = tabs.filter(function (a) { var s = a.querySelector("span"); return s.scrollWidth > a.clientWidth + 1 || s.getBoundingClientRect().height > 18; });
    t("375px 에서 이름이 한 줄·잘림 없음", bad.length === 0, bad.map(function (a) { return a.textContent; }).join(","));
    var last = tabs[tabs.length - 1].getBoundingClientRect();
    t("탭이 화면 안에", last.right <= window.innerWidth + 1, last.right + "/" + window.innerWidth);
  } catch (e) { t("예외", false, String(e)); }
  window.__uitest = R;
})();
