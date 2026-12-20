(function () {
  var STORE_KEY = "ggh-view";
  var ENGINE_KEY = "ggh-search-engine";
  var ENGINES = {
    duckduckgo: { label: "DuckDuckGo", url: "https://duckduckgo.com/" },
    google: { label: "Google", url: "https://www.google.com/search" },
    bing: { label: "Bing", url: "https://www.bing.com/search" },
    brave: { label: "Brave", url: "https://search.brave.com/search" }
  };

  function showView(root, key) {
    root.querySelectorAll("[data-ggh-view]").forEach(function (el) {
      el.hidden = el.getAttribute("data-ggh-view") !== key;
    });
  }

  function applySelection(root) {
    var select = root.querySelector("[data-ggh-select]");
    if (!select) return;
    var saved = localStorage.getItem(STORE_KEY);
    if (saved) {
      var option = Array.prototype.find.call(select.options, function (o) { return o.value === saved; });
      if (option) select.value = saved;
    }
    showView(root, select.value);
  }

  function applySearch(form) {
    var select = form.querySelector("[data-search-engine]");
    if (!select) return;
    var saved = localStorage.getItem(ENGINE_KEY);
    if (saved && ENGINES[saved]) select.value = saved;
    var engine = ENGINES[select.value] || ENGINES.duckduckgo;
    form.action = engine.url;
    var input = form.querySelector("input[name=q]");
    if (input) input.placeholder = engine.label + " Search";
  }

  function applyAll() {
    document.querySelectorAll(".ggh-root").forEach(applySelection);
    document.querySelectorAll("[data-search-form]").forEach(applySearch);
  }

  document.addEventListener("change", function (event) {
    var target = event.target;
    var viewSelect = target.closest && target.closest("[data-ggh-select]");
    if (viewSelect) {
      localStorage.setItem(STORE_KEY, viewSelect.value);
      showView(viewSelect.closest(".ggh-root"), viewSelect.value);
      return;
    }
    var engineSelect = target.closest && target.closest("[data-search-engine]");
    if (engineSelect) {
      localStorage.setItem(ENGINE_KEY, engineSelect.value);
      applySearch(engineSelect.closest("[data-search-form]"));
    }
  });

  var pending = false;
  function scheduleApply() {
    if (pending) return;
    pending = true;
    setTimeout(function () { pending = false; applyAll(); }, 100);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", scheduleApply);
  } else {
    scheduleApply();
  }

  // Glance injects and periodically re-fetches widget content; restore state after each swap.
  new MutationObserver(scheduleApply).observe(document.documentElement, { childList: true, subtree: true });
})();
