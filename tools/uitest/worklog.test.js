// 작업 문서 작성 (/a/work-new): 작업 계획서·작업 진행 내용 작성 방식 전환, [현재 시간] 버튼과 Alt+T.
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function pad(n) { return String(n).padStart(2, "0"); }
  try {
    var form = document.querySelector('form[action="/a/work-new"]');
    var titles = Array.prototype.map.call(form.querySelectorAll("details.fgroup > summary .fgroup-title"), function (e) { return e.textContent.trim(); });
    t("작업 계획서 → 사전 작업 … → 작업 진행 내용 → 특이 사항 순서",
      titles.indexOf("작업 계획서") >= 0 && titles.indexOf("작업 계획서") < titles.indexOf("사전 작업") && titles.indexOf("확인 및 점검") < titles.indexOf("작업 진행 내용") && titles.indexOf("작업 진행 내용") < titles.indexOf("특이 사항"), titles.join(","));
    function grp(name) { return Array.prototype.filter.call(form.querySelectorAll("details.fgroup"), function (d) { return d.querySelector(":scope > summary .fgroup-title").textContent.trim() === name; })[0]; }
    var pg = grp("작업 계획서");
    t("사전 작업·작업 내용·확인 및 점검은 작업 계획서 카드 안", ["사전 작업", "작업 내용", "확인 및 점검"].every(function (n) { var d = grp(n); return d && d.classList.contains("fsub") && d.parentElement.closest("details.fgroup") === pg; }));
    t("작업 진행 내용·특이 사항은 따로 카드", ["작업 진행 내용", "특이 사항"].every(function (n) { var d = grp(n); return d && !d.classList.contains("fsub") && !d.parentElement.closest("details.fgroup"); }));
    t("안쪽 묶음은 그림자 없음", getComputedStyle(grp("사전 작업")).boxShadow === "none", getComputedStyle(grp("사전 작업")).boxShadow);
    var sub = grp("사전 작업"), ta = sub.querySelector("textarea");
    ta.value = "점검"; ta.dispatchEvent(new Event("input", { bubbles: true }));
    t("안쪽 묶음에 쓰면 '작성됨' (안쪽·바깥 둘 다)", !sub.querySelector(":scope > summary .filled").hidden && !pg.querySelector(":scope > summary .filled").hidden);
    ta.value = ""; ta.dispatchEvent(new Event("input", { bubbles: true }));
    sub.open = false; t("안쪽 묶음 접기", !sub.open && pg.open); sub.open = true;
    var plan = form.querySelector('[name="prop_plan_format"]'), log = form.querySelector('[name="prop_log_format"]');
    t("기본: 계획서 체크리스트형, 진행 내용 간단 메모형", plan.value === "checklist" && log.value === "memo", plan.value + "/" + log.value);

    var pre = form.querySelector('textarea[name="sec_1"]');
    pre.value = "백업 확인\n- 승인";
    plan.value = "checklist"; plan.dispatchEvent(new Event("change"));
    t("계획서 체크리스트형으로: 줄이 체크 항목", pre.value === "- [ ] 백업 확인\n- [ ] 승인", pre.value);
    plan.value = "memo"; plan.dispatchEvent(new Event("change"));
    t("계획서 간단 메모형으로: 내용 유지", pre.value === "- 백업 확인\n- 승인", pre.value);

    var ta = form.querySelector('textarea[name="sec_4"]');
    var btn = ta.parentNode.querySelector(".time-btn");
    t("작업 진행 내용에 [현재 시간] 버튼", btn && btn.textContent.indexOf("현재 시간") >= 0 && btn.title.indexOf("Alt+T") >= 0);
    var d = new Date(), hm = pad(d.getHours()) + ":" + pad(d.getMinutes());
    ta.focus(); ta.value = ""; ta.setSelectionRange(0, 0);
    btn.click();
    t("빈 칸에서 누르면 '- HH:MM '", ta.value === "- " + hm + " " && ta.selectionStart === ta.value.length && document.activeElement === ta, JSON.stringify(ta.value));
    ta.setRangeText("서비스 중지", ta.selectionStart, ta.selectionStart, "end");
    var ev = new KeyboardEvent("keydown", { key: "t", code: "KeyT", altKey: true, bubbles: true, cancelable: true });
    ta.dispatchEvent(ev);
    t("줄 중간에서 Alt+T → 새 줄에 시각", ev.defaultPrevented && ta.value === "- " + hm + " 서비스 중지\n- " + hm + " ", JSON.stringify(ta.value));
    var wd = form.querySelector('[name="prop_work_date"]');
    wd.value = "2020-01-01";
    ta.value = ""; ta.setSelectionRange(0, 0); btn.click();
    var today = d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
    t("작업일이 오늘이 아니면 날짜도", ta.value === "- " + today + " " + hm + " ", JSON.stringify(ta.value));
    var ime = new KeyboardEvent("keydown", { key: "t", code: "KeyT", altKey: true, isComposing: true, bubbles: true, cancelable: true });
    ta.dispatchEvent(ime);
    t("한글 입력 중에는 Alt+T 무시", !ime.defaultPrevented);
  } catch (e) {
    t("예외", false, String(e));
  }
  window.__uitest = R;
})();
