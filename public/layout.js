(function () {
    'use strict';

    // Back to the previous page of the application when there is one, otherwise back_url.
    document.getElementById('sstBack').addEventListener('click', function (event) {
        if (document.referrer.indexOf(window.location.origin + '/') === 0 && window.history.length > 1) {
            event.preventDefault();
            window.history.back();
        }
    });

    var bar = document.getElementById('sstBar');

    // Mirror the overall status the page shows in its hero.
    var hero = document.getElementById('sstHero');
    var heroTitle = document.getElementById('sstHeroTitle');
    var barText = document.getElementById('sstBarText');

    // Pages without a live status (the monthly report) hide the status pill.
    if (!hero || !heroTitle) {
        var live = document.querySelector('.sst-live');
        if (live) {
            live.style.display = 'none';
        }
        return;
    }

    function sync() {
        var level = hero.dataset.level || 'loading';
        var text = heroTitle.textContent.trim();

        if (bar.dataset.level !== level) {
            bar.dataset.level = level;
        }
        if (barText.textContent !== text) {
            barText.textContent = text;
        }
    }

    sync();
    new MutationObserver(sync).observe(hero, {attributes: true, attributeFilter: ['data-level']});
    new MutationObserver(sync).observe(heroTitle, {childList: true, characterData: true, subtree: true});
})();
