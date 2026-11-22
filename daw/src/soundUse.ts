/**
 * What the sound editor says about the phrases that play a sound. Sharing
 * matters only when two or more phrases play it, because only then does an
 * edit reach other places. So one phrase gets no label.
 */
export function soundUseLabel(phrases: number | undefined): { text: string; title: string } | null {
  if (phrases == null) return { text: "This track only", title: "This sound plays only on this track." };
  if (phrases <= 1) return null;
  return {
    text: `Shared by ${phrases} phrases`,
    title: `A change here changes all ${phrases} phrases. To change one only, choose "Make a private copy" in the sound's menu.`,
  };
}
