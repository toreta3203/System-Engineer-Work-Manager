// 날짜·시간 고르기 (PC): 앱 모양의 작은 창, 값 형식 YYYY-MM-DD 유지, 키보드.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function pad(n) { return String(n).padStart(2, "0"); }
  function key(el, k, o) { var e = new KeyboardEvent("keydown", Object.assign({ key: k, bubbles: true, cancelable: true }, o || {})); el.dispatchEvent(e); return e; }
  try {
    var wd = document.querySelector('[name="prop_work_date"]');
    t("작업일 칸이 앱 날짜 칸으로 바뀜", wd && wd.getAttribute("data-picker") === "date" && wd.type === "text" && wd.parentNode.classList.contains("dp-wrap") && wd.parentNode.querySelector(".dp-btn"));
    wd.value = "2026-12-18";
    wd.focus(); wd.click();
    var pop = document.querySelector(".dp-pop.dp");
    t("누르면 달력이 열림", pop && pop.querySelector(".dp-title").textContent === "2026년 12월" && wd.getAttribute("aria-expanded") === "true");
    var wds = Array.prototype.map.call(pop.querySelectorAll(".dp-wd"), function (e) { return e.textContent; }).join("");
    t("요일 일~토", wds === "일월화수목금토", wds);
    var sel = pop.querySelector(".dp-day.sel");
    t("고른 날 표시", sel && sel.getAttribute("data-date") === "2026-12-18");
    t("고른 날은 둥근 모양", getComputedStyle(sel).borderRadius.indexOf("999") === 0 || parseFloat(getComputedStyle(sel).borderTopLeftRadius) > 10, getComputedStyle(sel).borderTopLeftRadius);
    t("창 모서리 둥금", parseFloat(getComputedStyle(pop).borderTopLeftRadius) >= 12, getComputedStyle(pop).borderTopLeftRadius);
    key(wd, "ArrowRight"); key(wd, "ArrowDown");
    var hi = document.querySelector(".dp-day.hi");
    t("화살표로 날 이동 (→, ↓ = +8일)", hi && hi.getAttribute("data-date") === "2026-12-26", hi && hi.getAttribute("data-date"));
    var en = key(wd, "Enter");
    t("Enter 로 고르면 값이 YYYY-MM-DD, 창 닫힘", en.defaultPrevented && wd.value === "2026-12-26" && !document.querySelector(".dp-pop"), wd.value);
    wd.click();
    document.querySelector('.dp-nav[aria-label="다음 달"]').click();
    t("다음 달", document.querySelector(".dp-title").textContent === "2027년 1월");
    document.querySelector('.dp-day[data-date="2027-01-05"]').click();
    t("날짜 누르면 입력", wd.value === "2027-01-05" && !document.querySelector(".dp-pop"), wd.value);
    wd.click();
    key(wd, "Escape");
    t("Esc 로 닫힘", !document.querySelector(".dp-pop"));
    wd.click();
    document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    t("바깥 누르면 닫힘", !document.querySelector(".dp-pop"));
    wd.value = "20261231"; wd.dispatchEvent(new Event("input", { bubbles: true })); wd.blur();
    t("숫자만 입력해도 2026-12-31 로", wd.value === "2026-12-31", wd.value);
    wd.focus(); wd.click();
    var d = new Date(), today = d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
    Array.prototype.filter.call(document.querySelectorAll(".dp-link"), function (b) { return b.textContent === "오늘"; })[0].click();
    t("오늘 버튼", wd.value === today, wd.value);
    wd.click();
    Array.prototype.filter.call(document.querySelectorAll(".dp-link"), function (b) { return b.textContent === "지우기"; })[0].click();
    t("지우기 버튼", wd.value === "" && wd.classList.contains("empty"));

    // 시간 고르기: 같은 모듈을 시험용 time 칸에 붙여 본다
    var tf = document.createElement("input"); tf.type = "time"; tf.value = "14:35";
    var host = document.createElement("label"); host.className = "field"; host.appendChild(tf); document.querySelector("main").appendChild(host);
    window.ewmPicker(host);
    tf.focus(); tf.click();
    var tp = document.querySelector(".dp-pop.tp");
    var sels = tp && Array.prototype.map.call(tp.querySelectorAll(".tp-item.sel"), function (e) { return e.textContent; }).join(",");
    t("시간 창: 오후 2시 35분 선택 표시", sels === "오후,2,35", sels);
    Array.prototype.filter.call(tp.querySelectorAll(".tp-item"), function (b) { return b.textContent === "오전"; })[0].click();
    t("오전 누르면 02:35", tf.value === "02:35", tf.value);
    Array.prototype.filter.call(document.querySelectorAll(".dp-pop.tp .tp-item"), function (b) { return b.textContent === "12"; })[0].click();
    t("오전 12시 = 00:35", tf.value === "00:35", tf.value);
    key(tf, "ArrowUp");
    t("↑ 5분", tf.value === "00:40", tf.value);
    key(tf, "Enter");
    t("Enter 로 닫힘", !document.querySelector(".dp-pop"));
    tf.value = "930"; tf.blur();
    t("930 → 09:30", tf.value === "09:30", tf.value);
    host.remove();
  } catch (e) {
    t("예외", false, String(e));
  }
  window.__uitest = R;
})();
