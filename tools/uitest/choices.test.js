// 선택지 관리 시험 (/settings): 정렬 방식 변경·추가·삭제가 페이지를 옮기지 않고 그 카드만 바꾸는지.
// 실제 설정이 바뀌므로 시험용 서버에서만 돌린다 (run.sh 참고).
// 페이지가 다시 불러와지면 이 스크립트가 사라져 결과가 나오지 않으므로 시험기는 timeout 으로 실패한다.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function wait(cond, cb, n) {
    n = n || 0;
    if (cond()) return cb(true);
    if (n > 50) return cb(false);
    setTimeout(function () { wait(cond, cb, n + 1); }, 100);
  }
  function box() { return document.getElementById("choice-customer"); }
  var navigated = false;
  window.addEventListener("beforeunload", function () { navigated = true; });
  window.__stay = "same-page";
  var y0;
  try {
    var b0 = box();
    b0.open = true;
    window.scrollTo(0, b0.getBoundingClientRect().top + window.scrollY - 100);
    y0 = window.scrollY;
    b0.querySelector('.choice-sort button[value="name"]').click();
    wait(function () { return box() !== b0; }, function (ok) {
      var b1 = box();
      t("이름순: 카드만 바뀜", ok && b1.getAttribute("data-sort") === "name", b1 && b1.getAttribute("data-sort"));
      t("이름순: 카드가 열린 채", b1.open);
      t("이름순: 같은 페이지 (이동 없음)", window.__stay === "same-page" && !navigated);
      t("이름순: 스크롤 유지", Math.abs(window.scrollY - y0) < 2, window.scrollY + " vs " + y0);

      b1.querySelector('.choice-sort button[value="usage"]').click();
      wait(function () { return box() !== b1; }, function (ok2) {
        var b2 = box();
        t("사용 많은 순: 카드만 바뀜", ok2 && b2.getAttribute("data-sort") === "usage", b2 && b2.getAttribute("data-sort"));

        var top2 = b2.getBoundingClientRect().top;
        var inp = b2.querySelector('.inline-add input[name="value"]');
        inp.value = "시험고객사ZZ";
        b2.querySelector(".inline-add button").click();
        wait(function () { return box() !== b2; }, function (ok3) {
          var b3 = box();
          var chip = b3.querySelector('.chip[data-v="시험고객사ZZ"]');
          t("추가: 칩이 생김", ok3 && chip);
          var ni = b3.querySelector('.inline-add input[name="value"]');
          t("추가: 입력 칸 비고 포커스 유지", ni.value === "" && document.activeElement === ni);
          t("추가: 같은 페이지 (이동 없음)", window.__stay === "same-page" && !navigated);
          t("추가: 카드 위치 그대로", Math.abs(b3.getBoundingClientRect().top - top2) < 1, b3.getBoundingClientRect().top + " vs " + top2);
          t("추가: 스크롤 유지", Math.abs(window.scrollY - y0) < 2, window.scrollY + " vs " + y0);

          chip.querySelector(".chip-x").click();
          wait(function () { return box() !== b3; }, function (ok4) {
            var b4 = box();
            t("삭제: 칩이 없어짐", ok4 && !b4.querySelector('.chip[data-v="시험고객사ZZ"]'));
            t("삭제: 같은 페이지 (이동 없음)", window.__stay === "same-page" && !navigated);
            window.__uitest = R;
          });
        });
      });
    });
  } catch (e) {
    t("예외", false, String(e));
    window.__uitest = R;
  }
})();
