/** Leave a value field without dropping the focus to the page: go to the
 *  slider that sets the same value, when one sits beside the field. */
export function leaveValueField(field: HTMLElement) {
  let scope: HTMLElement | null = field.parentElement;
  for (let level = 0; scope && level < 3; level++, scope = scope.parentElement) {
    const slider = scope.querySelector<HTMLElement>('input[type="range"], [role="slider"]');
    if (slider && slider !== field) { slider.focus(); return; }
  }
  field.blur();
}
