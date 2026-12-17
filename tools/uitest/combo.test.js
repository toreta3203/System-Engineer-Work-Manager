// 선택지 자동완성 시험: 새 기술 문서의 '고객사' 칸 (/a/doc-new)
(function () {
  var R = [];
  function t(name, ok, detail) { R.push({ name: name, ok: !!ok, detail: detail || "" }); }
  function key(el, k, shift) {
    var ev = new KeyboardEvent("keydown", { key: k, shiftKey: !!shift, bubbles: true, cancelable: true });
    el.dispatchEvent(ev);
    return ev.defaultPrevented;
  }
  function type(inp, v) { inp.focus(); inp.value = v; inp.dispatchEvent(new Event("input", { bubbles: true })); }
  function vis(list) { return Array.prototype.filter.call(list.querySelectorAll("li[data-v]"), function (o) { return !o.hidden; }); }
  try {
    document.querySelectorAll("details").forEach(function (d) { d.open = true; });
    var inp = document.querySelector('input[name="prop_customer"]');
    var list = document.getElementById(inp.getAttribute("data-choices"));
    t("고객사 칸은 combobox", inp.getAttribute("role") === "combobox" && list.getAttribute("role") === "listbox");

    inp.focus();
    t("비어 있으면 12개만 + 전체 보기", vis(list).length <= 12 && !list.querySelector(".combo-more").hidden, "보임 " + vis(list).length);

    type(inp, "KC");
    var v = vis(list);
    t("'KC' → KCB 만 남음", v.length === 1 && v[0].getAttribute("data-v") === "KCB", v.map(function (o) { return o.dataset.v; }).join(","));
    t("목록이 열림 (aria-expanded)", !list.hidden && inp.getAttribute("aria-expanded") === "true");

    key(inp, "Tab");
    t("Tab → 첫 후보로 포커스", document.activeElement === v[0], "active=" + (document.activeElement && document.activeElement.outerHTML.slice(0, 60)));
    inp.dispatchEvent(new FocusEvent("focusout", { bubbles: true, relatedTarget: v[0] }));
    t("후보로 옮겨도 목록이 닫히지 않음", !list.hidden);

    key(document.activeElement, "Enter");
    t("Enter → KCB 가 들어감", inp.value === "KCB", "value=" + inp.value);
    t("Enter 후 목록 닫힘", list.hidden);
    t("Enter 후 다음 칸으로 이동", document.activeElement !== inp && document.activeElement.tagName !== "LI", "active=" + document.activeElement.name);

    type(inp, "kc");
    t("소문자 'kc' 도 KCB", vis(list).length === 1);
    t("후보 하나일 때 입력 칸에서 바로 Enter", key(inp, "Enter") && inp.value === "KCB");

    type(inp, "SKT");
    v = vis(list);
    t("'SKT' → 3개", v.length === 3, v.length + "");
    key(inp, "Tab");
    key(document.activeElement, "Tab");
    t("Tab Tab → 두 번째 후보", document.activeElement === v[1]);
    key(document.activeElement, "Tab", true);
    t("Shift+Tab → 첫 번째 후보", document.activeElement === v[0]);
    key(document.activeElement, "Tab"); key(document.activeElement, "Tab");
    t("마지막 후보까지 이동", document.activeElement === v[2]);
    key(document.activeElement, "Tab");
    t("마지막에서 Tab → 목록 닫히고 다음 칸으로", list.hidden && document.activeElement !== inp && document.activeElement.tagName !== "LI", "active=" + document.activeElement.name);

    type(inp, "ㅅㅎ");
    v = vis(list).map(function (o) { return o.dataset.v; });
    t("초성 'ㅅㅎ' → 수협은행 포함", v.indexOf("수협은행") >= 0, v.join(","));

    var tags = document.querySelector('input[name="tags"]');
    if (tags && tags.hasAttribute("data-multi")) {
      var tl = document.getElementById(tags.getAttribute("data-choices"));
      var first = vis(tl)[0];
      if (first) {
        type(tags, first.dataset.v.slice(0, 2));
        key(tags, "Tab");
        key(document.activeElement, "Enter");
        t("태그: Enter 로 추가 후 입력 칸에 머무름", document.activeElement === tags && /, $/.test(tags.value), tags.value);
      }
    }
  } catch (e) { t("예외 없음", false, String(e)); }
  window.__uitest = R;
})();
