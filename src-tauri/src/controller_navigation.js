(action => {
    const panel = document.querySelector('.floating-panel');
    if (!panel) return;
    const controls = [...panel.querySelectorAll('button, input:not([type="hidden"]), select, textarea, [tabindex]:not([tabindex="-1"])')]
        .filter(el => !el.disabled && el.getClientRects().length && getComputedStyle(el).visibility !== 'hidden');
    const selected = panel.querySelector('.controller-selected');
    const select = el => {
        if (!el) return;
        panel.querySelectorAll('.controller-selected').forEach(node => node.classList.remove('controller-selected'));
        el.classList.add('controller-selected');
        el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    };
    if (action === 'paste' || action === 'search') {
        const target = panel.querySelector(action === 'paste' ? '.controller-paste' : '.panel-search');
        if (target && !target.disabled) { select(target); target.click(); }
        return;
    }
    if (action === 'activate') {
        const target = controls.includes(selected) ? selected : controls[0];
        if (target) { select(target); target.click(); }
        return;
    }
    if (!controls.length) return;
    const index = controls.indexOf(selected);
    const delta = action === 'up' || action === 'left' ? -1 : 1;
    select(controls[index < 0 ? (delta > 0 ? 0 : controls.length - 1) : (index + delta + controls.length) % controls.length]);
})(CONTROLLER_ACTION);
