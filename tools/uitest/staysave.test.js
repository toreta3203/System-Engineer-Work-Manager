// 저장 후 계속 작성: 새 작업 문서 → 수정 화면(펼친 묶음 유지) → 화면 이동 없이 여러 번 저장, ⌘S.
// 페이지가 옮겨 가면 시험기가 이 스크립트를 다시 넣는다: 단계는 sessionStorage 에 둔다.
(function () {
  var K = "uitest-stay", R = JSON.parse(sessionStorage.getItem(K + "-r") || "[]");
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function end() { sessionStorage.removeItem(K); sessionStorage.removeItem(K + "-r"); window.__uitest = R; }
  function wait(cond, ms) {
    return new Promise(function (res) {
      var t0 = Date.now();
      (function loop() { if (cond() || Date.now() - t0 > ms) res(cond()); else setTimeout(loop, 50); })();
    });
  }
  function docText(uid) { return fetch("/p/doc?uid=" + encodeURIComponent(uid)).then(function (r) { return r.text(); }); }
  var phase = sessionStorage.getItem(K);
  try {
    if (!phase) {
      var b = document.querySelector("form.form button[data-stay]");
      t("새 작업 문서에 [저장 후 계속 작성] 버튼", b && b.textContent === "저장 후 계속 작성" && b.closest(".form-actions") && b.classList.contains("secondary"));
      t("[바로 저장] 버튼도 그대로", Array.prototype.some.call(document.querySelectorAll(".form-actions button"), function (x) { return x.textContent === "바로 저장"; }));
      document.querySelector('[name="title"]').value = "계속 작성 시험";
      document.querySelector('[name="prop_work_date"]').value = "2026-12-18";
      var sec = document.querySelector('textarea[name="sec_1"]');
      sec.value = "첫 줄";
      var groups = document.querySelectorAll("details.fgroup");
      var g = groups[groups.length - 1];
      g.open = true;
      sessionStorage.setItem(K, "1");
      sessionStorage.setItem(K + "-open", g.querySelector(".fgroup-title").textContent.replace(/ · 추가$/, ""));
      sessionStorage.setItem(K + "-r", JSON.stringify(R));
      b.click();
      return; // 수정 화면으로 옮겨 간 뒤 이어서
    }
    if (phase === "1") {
      sessionStorage.setItem(K, "2");
      var uid = new URLSearchParams(location.search).get("uid") || "";
      t("저장 후 같은 문서의 수정 화면으로", location.pathname === "/a/doc-edit" && uid.indexOf("doc:") === 0, location.href);
      t("주소의 saved= 는 지움", location.search.indexOf("saved=") < 0, location.search);
      var st = document.querySelector(".form-actions .save-status");
      t("버튼 줄에 '저장됨 HH:MM'", st && /^저장됨 \d\d:\d\d$/.test(st.textContent), st && st.textContent);
      var want = sessionStorage.getItem(K + "-open");
      var g2 = Array.prototype.filter.call(document.querySelectorAll("details.fgroup"), function (d) { return d.querySelector(".fgroup-title").textContent.replace(/ · 추가$/, "") === want; })[0];
      t("펼쳐 둔 묶음은 그대로 펼침", g2 && g2.open, want);
      var b2 = document.querySelector("form.form button[data-stay]");
      t("수정 화면에도 [저장 후 계속 작성]", !!b2);
      var ta = Array.prototype.filter.call(document.querySelectorAll("form.form textarea"), function (x) { return x.value.indexOf("첫 줄") >= 0; })[0];
      t("쓴 내용이 수정 화면에 있음", !!ta);
      window.__mark = 1;
      var v0 = document.querySelector("input[name=version]").value;
      ta.value += "\n둘째 줄";
      window.scrollTo(0, 200);
      var y0 = window.scrollY;
      b2.click();
      wait(function () { return !b2.disabled && /^저장됨/.test(st.textContent) && document.querySelector("input[name=version]").value !== v0; }, 8000).then(function (ok) {
        t("두 번째 저장: 화면 이동 없음", ok && window.__mark === 1 && location.pathname === "/a/doc-edit", st.textContent);
        t("새 버전을 받음", document.querySelector("input[name=version]").value !== v0);
        t("스크롤 위치 그대로", Math.abs(window.scrollY - y0) < 2, window.scrollY + " / " + y0);
        return docText(uid);
      }).then(function (html) {
        t("원본에 둘째 줄 저장", html.indexOf("둘째 줄") >= 0);
        var v1 = document.querySelector("input[name=version]").value;
        ta.value += "\n셋째 줄";
        st.textContent = "";
        document.dispatchEvent(new KeyboardEvent("keydown", { key: "s", metaKey: true, bubbles: true, cancelable: true }));
        return wait(function () { return /^저장됨/.test(st.textContent) && document.querySelector("input[name=version]").value !== v1; }, 8000);
      }).then(function (ok) {
        t("⌘S 로 세 번째 저장 (충돌 없음)", ok && window.__mark === 1, st.textContent);
        return docText(uid);
      }).then(function (html) {
        t("원본에 셋째 줄 저장", html.indexOf("셋째 줄") >= 0);
        t("숨은 stay 칸이 남지 않음", !document.querySelector('form.form input[type=hidden][name="stay"]'));
        end();
      }).catch(function (e) { t("예외", false, String(e)); end(); });
      return;
    }
    // 2단계 뒤에 다시 들어왔다면 페이지가 옮겨 간 것
    t("저장 중 페이지가 옮겨 가지 않음", false, location.href);
    end();
  } catch (e) {
    t("예외", false, String(e));
    end();
  }
})();
