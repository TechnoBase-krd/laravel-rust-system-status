(function () {
    var input = document.getElementById('sstMonth');
    input.addEventListener('change', function () {
        if (/^\d{4}-\d{2}$/.test(input.value)) {
            window.location.href = input.dataset.url.replace('0000-00', input.value);
        }
    });
    document.getElementById('sstPrint').addEventListener('click', function () {
        window.print();
    });
})();
