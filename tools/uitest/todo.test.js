// 할 일 시험 (/p/todo): 추가·체크가 페이지를 옮기지 않고 그 자리에서 바뀌는지.
// 파일이 바뀌므로 시험용 서버에서만 돌린다 (run.sh 참고). 페이지가 다시 불러와지면 결과가 안 나와 timeout 으로 실패한다.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function wait(cond, cb, n) {
    n = n || 0;
    if (cond()) return cb(true);
    if (n > 50) return cb(false);
    setTimeout(function () { wait(cond, cb, n + 1); }, 100);
  }
  function titles() { return Array.prototype.map.call(document.querySelectorAll("li.check .check-title"), function (e) { return e.textContent.trim(); }); }
  var navigated = false;
  window.addEventListener("beforeunload", function () { navigated = true; });
  window.__stay = "same-page";
  try {
    var form = document.querySelector('form[action="/a/todo-add"]');
    var inp = form.querySelector('input[name="text"]');
    inp.focus();
    var y0 = window.scrollY, f0 = form.getBoundingClientRect().top;
    inp.value = "시험 할 일 하나";
    form.querySelector('button[type="submit"]').click();
    wait(function () { return titles().indexOf("시험 할 일 하나") >= 0; }, function (ok) {
      t("추가: 목록에 바로 보임", ok, titles().join(","));
      t("추가: 같은 페이지 (이동 없음)", window.__stay === "same-page" && !navigated);
      var ni = document.querySelector('form[action="/a/todo-add"] input[name="text"]');
      t("추가: 입력 칸 비고 포커스 유지", ni && ni.value === "" && document.activeElement === ni, ni && ni.value);
      var nf = document.querySelector('form[action="/a/todo-add"]');
      t("추가: 스크롤·입력 양식 위치 그대로", window.scrollY === y0 && Math.abs(nf.getBoundingClientRect().top - f0) < 1, window.scrollY + "/" + nf.getBoundingClientRect().top + " vs " + y0 + "/" + f0);
      t("추가: 주소에 안내 문구 남지 않음", location.search.indexOf("msg=") < 0, location.href);
      var cnt = document.querySelector('.segctl .seg.on .cnt');
      t("추가: 개수 갱신", cnt && cnt.textContent.trim() === "1", cnt && cnt.textContent);

      var tick = document.querySelector("li.check button.tick");
      tick.click();
      wait(function () { return titles().indexOf("시험 할 일 하나") < 0; }, function (ok2) {
        t("체크: 할 일 목록에서 빠짐", ok2, titles().join(","));
        t("체크: 같은 페이지 (이동 없음)", window.__stay === "same-page" && !navigated);
        var done = document.querySelector('.segctl a[href*="show=done"] .cnt');
        t("체크: 완료 개수 갱신", done && done.textContent.trim() === "1", done && done.textContent);
        window.__uitest = R;
      });
    });
  } catch (e) {
    t("예외", false, String(e));
    window.__uitest = R;
  }
})();
