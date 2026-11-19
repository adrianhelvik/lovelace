// @vitest-environment jsdom
import { Show, createSignal } from "solid-js";
import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { describe, expect, it, vi } from "vitest";

import ChoiceDialogHost from "./components/ChoiceDialogHost";
import SourceWorkspace from "./components/SourceWorkspace";

describe("Lovelace source workspace", () => {
  it("keeps edits made while an earlier draft is being applied", async () => {
    const [source, setSource] = createSignal("song original { }\nplay(original)");
    let finishApply!: (canonical: string) => void;
    const apply = vi.fn(() => new Promise<string>((resolve) => { finishApply = resolve; }));
    const onDraftChange = vi.fn();
    const view = render(() => (
      <SourceWorkspace
        source={source()}
        loading={false}
        loadError={null}
        onApplyAndPlay={apply}
        onDraftChange={onDraftChange}
        onClose={() => {}}
      />
    ));
    const editor = view.getByRole("textbox", { name: "Lovelace source editor" }) as HTMLTextAreaElement;
    const submitted = "song first_edit { }\nplay(first_edit)";
    const continued = "song next_idea { }\nplay(next_idea)";
    const canonical = "song first_edit {\n}\nplay(first_edit)";
    await fireEvent.input(editor, { target: { value: submitted } });
    await fireEvent.click(view.getByRole("button", { name: "Apply & play" }));
    await fireEvent.input(editor, { target: { value: continued } });
    setSource(canonical);
    finishApply(canonical);

    await waitFor(() => expect(view.getByRole("button", { name: "Apply & play" })).toBeTruthy());
    expect(apply).toHaveBeenCalledExactlyOnceWith(submitted);
    expect(editor.value).toBe(continued);
    expect(onDraftChange).toHaveBeenLastCalledWith({ text: continued, baseline: canonical });
    expect(view.getByRole("status").textContent).toContain("Draft not applied");
  });

  it("keeps an invalid draft and the last valid project in place", async () => {
    const apply = vi.fn(async () => {
      throw new Error("parse errors: expected `}` at line 3");
    });
    const view = render(() => (
      <SourceWorkspace
        source={"song valid { }\nplay(valid)"}
        loading={false}
        loadError={null}
        onApplyAndPlay={apply}
        onClose={() => {}}
      />
    ));
    const editor = view.getByRole("textbox", {
      name: "Lovelace source editor",
    }) as HTMLTextAreaElement;
    await waitFor(() => expect(document.activeElement).toBe(editor));

    await fireEvent.input(editor, { target: { value: "song broken {" } });
    await fireEvent.keyDown(editor, { key: "Enter", ctrlKey: true });

    await waitFor(() => expect(apply).toHaveBeenCalledWith("song broken {"));
    await waitFor(() =>
      expect(view.getByRole("alert").textContent).toContain(
        "parse errors: expected `}` at line 3",
      ),
    );
    expect(editor.value).toBe("song broken {");
  });

  it("normalizes a valid apply and protects a draft from later GUI edits", async () => {
    const nativeConfirm = vi.fn(() => true);
    vi.stubGlobal("confirm", nativeConfirm);
    const [source, setSource] = createSignal("song first { }\nplay(first)");
    const apply = vi.fn(async () => "song normalized { }\nplay(normalized)");
    const view = render(() => (<>
      <SourceWorkspace
        source={source()}
        loading={false}
        loadError={null}
        onApplyAndPlay={apply}
        onClose={() => {}}
      />
      <ChoiceDialogHost />
    </>));
    const editor = view.getByRole("textbox", {
      name: "Lovelace source editor",
    }) as HTMLTextAreaElement;

    await fireEvent.input(editor, { target: { value: "song draft { }" } });
    await fireEvent.keyDown(editor, { key: "Enter", metaKey: true });
    await waitFor(() =>
      expect(editor.value).toBe("song normalized { }\nplay(normalized)"),
    );
    expect(view.getByRole("status").textContent).toContain("Applied and playing");

    await fireEvent.input(editor, { target: { value: "song local_draft { }" } });
    setSource("song changed_in_gui { }\nplay(changed_in_gui)");
    await waitFor(() =>
      expect(view.getByRole("status").textContent).toContain(
        "The GUI changed after this draft began",
      ),
    );
    expect(editor.value).toBe("song local_draft { }");

    await fireEvent.click(view.getByRole("button", { name: "Reset from GUI" }));
    await screen.findByRole("dialog", { name: "Discard your source edits?" });
    expect(editor.value).toBe("song local_draft { }");
    await fireEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(editor.value).toBe("song changed_in_gui { }\nplay(changed_in_gui)");
    expect(nativeConfirm).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });

  it("restores and reports an unapplied draft without discarding it on close", async () => {
    const close = vi.fn();
    const onDraftChange = vi.fn();
    const recovered = {
      text: "song unfinished {",
      baseline: "song safe { }\nplay(safe)",
    };
    const [open, setOpen] = createSignal(true);
    const [retained, setRetained] = createSignal(recovered);
    const view = render(() => (
      <Show when={open()}>
        <SourceWorkspace
          source={recovered.baseline}
          loading={false}
          loadError={null}
          initialDraft={retained()}
          onDraftChange={(draft) => {
            onDraftChange(draft);
            if (draft) setRetained(draft);
          }}
          onApplyAndPlay={async (source) => source}
          onClose={() => {
            close();
            setOpen(false);
          }}
        />
      </Show>
    ));

    expect(
      (view.getByRole("textbox", {
        name: "Lovelace source editor",
      }) as HTMLTextAreaElement).value,
    ).toBe(recovered.text);
    expect(onDraftChange).toHaveBeenLastCalledWith(recovered);
    await fireEvent.click(
      view.getByRole("button", { name: /close source workspace/i }),
    );
    expect(close).toHaveBeenCalledOnce();
    expect(onDraftChange).toHaveBeenLastCalledWith(recovered);
    expect(view.queryByRole("textbox")).toBeNull();

    setOpen(true);
    await waitFor(() =>
      expect(
        (view.getByRole("textbox", {
          name: "Lovelace source editor",
        }) as HTMLTextAreaElement).value,
      ).toBe(recovered.text),
    );
  });
});
