#[cfg(not(target_family = "wasm"))]
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    Action, App, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, KeyBinding,
    KeyBindingContextPredicate, SharedString, Subscription, Task, Window, actions, div, prelude::*,
    px, relative, rgb,
};

use crate::{
    ledger::{Category, Cents, Kind, Ledger, Transaction, TransactionId},
    text_input::{self, TextInput},
    theme,
};

actions!(budget_tracker, [Submit, FocusNext, FocusPrevious, Quit]);

pub fn bind_keys(cx: &mut App) {
    fn binding(
        keystrokes: &str,
        action: impl Action,
        context: Option<&str>,
        cx: &App,
    ) -> KeyBinding {
        let context = context.map(|context| {
            Rc::new(KeyBindingContextPredicate::parse(context).expect("valid key context"))
        });
        KeyBinding::load(keystrokes, Box::new(action), context, false, None, cx)
            .expect("valid keystroke")
    }

    let input = Some(text_input::KEY_CONTEXT);
    let bindings = vec![
        binding("backspace", text_input::Backspace, input, cx),
        binding("delete", text_input::Delete, input, cx),
        binding("left", text_input::Left, input, cx),
        binding("right", text_input::Right, input, cx),
        binding("shift-left", text_input::SelectLeft, input, cx),
        binding("shift-right", text_input::SelectRight, input, cx),
        binding("home", text_input::Home, input, cx),
        binding("end", text_input::End, input, cx),
        binding("secondary-a", text_input::SelectAll, input, cx),
        binding("secondary-c", text_input::Copy, input, cx),
        binding("secondary-x", text_input::Cut, input, cx),
        binding("secondary-v", text_input::Paste, input, cx),
        binding("enter", Submit, None, cx),
        binding("tab", FocusNext, None, cx),
        binding("shift-tab", FocusPrevious, None, cx),
        binding("secondary-q", Quit, None, cx),
    ];
    cx.bind_keys(bindings);
}

/// Where the ledger is kept between runs.
pub enum Storage {
    #[cfg(not(target_family = "wasm"))]
    File(PathBuf),
    /// The browser's storage, reached through `window.budgetStore` on the page.
    #[cfg(target_family = "wasm")]
    Browser,
    /// Nothing is saved: used by tests, and after a load error so a damaged file isn't overwritten.
    Memory,
}

/// How the screen is arranged: side by side on a desktop, stacked on a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Wide,
    Compact,
}

impl Layout {
    const COMPACT_BELOW: gpui::Pixels = px(720.);

    fn for_window(window: &Window) -> Self {
        if window.viewport_size().width < Self::COMPACT_BELOW {
            Layout::Compact
        } else {
            Layout::Wide
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Income,
    Expense,
}

pub struct BudgetView {
    ledger: Ledger,
    storage: Storage,
    description: Entity<TextInput>,
    amount: Entity<TextInput>,
    entry_kind: EntryKind,
    category: Category,
    form_error: Option<SharedString>,
    storage_error: Option<SharedString>,
    pending_save: Option<Task<()>>,
    focus_handle: FocusHandle,
    _quit_subscription: Subscription,
}

impl BudgetView {
    pub fn new(
        ledger: Ledger,
        storage: Storage,
        storage_error: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let description = cx.new(|cx| TextInput::new("What was it? e.g. Groceries", 1, cx));
        let amount = cx.new(|cx| TextInput::new("0.00", 2, cx));
        window.focus(&description.focus_handle(cx), cx);
        let quit_subscription = cx.on_app_quit(|this, _| {
            let pending_save = this.pending_save.take();
            async move {
                if let Some(pending_save) = pending_save {
                    pending_save.await;
                }
            }
        });
        Self {
            ledger,
            storage,
            description,
            amount,
            entry_kind: EntryKind::Expense,
            category: Category::Food,
            form_error: None,
            storage_error,
            pending_save: None,
            focus_handle: cx.focus_handle(),
            _quit_subscription: quit_subscription,
        }
    }

    #[cfg(test)]
    pub fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        let amount = match Cents::parse(self.amount.read(cx).text()) {
            Ok(amount) => amount,
            Err(error) => {
                self.form_error = Some(error.to_string().into());
                window.focus(&self.amount.focus_handle(cx), cx);
                cx.notify();
                return;
            }
        };
        let kind = match self.entry_kind {
            EntryKind::Income => Kind::Income,
            EntryKind::Expense => Kind::Expense(self.category),
        };
        let description = match self.description.read(cx).text().trim() {
            "" => match kind {
                Kind::Income => "Income".to_string(),
                Kind::Expense(category) => category.label().to_string(),
            },
            description => description.to_string(),
        };

        self.ledger.add(description, amount, kind);
        self.form_error = None;
        self.description
            .update(cx, |input, cx| input.clear(window, cx));
        self.amount.update(cx, |input, cx| input.clear(window, cx));
        window.focus(&self.description.focus_handle(cx), cx);
        self.save(cx);
        cx.notify();
    }

    fn remove(&mut self, id: TransactionId, cx: &mut Context<Self>) {
        if self.ledger.remove(id).is_some() {
            self.save(cx);
            cx.notify();
        }
    }

    fn set_entry_kind(&mut self, entry_kind: EntryKind, cx: &mut Context<Self>) {
        self.entry_kind = entry_kind;
        cx.notify();
    }

    fn set_category(&mut self, category: Category, cx: &mut Context<Self>) {
        self.category = category;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if matches!(self.storage, Storage::Memory) {
            return;
        }
        let json = match self.ledger.to_json() {
            Ok(json) => json,
            Err(error) => {
                self.storage_error = Some(format!("Could not save: {error}").into());
                return;
            }
        };
        // Chain onto the previous write so an older snapshot never lands after a newer one.
        let previous = self.pending_save.take();
        let write: Task<Result<(), String>> = match &self.storage {
            Storage::Memory => return,
            #[cfg(not(target_family = "wasm"))]
            Storage::File(path) => {
                let path = path.clone();
                cx.background_spawn(async move {
                    if let Some(previous) = previous {
                        previous.await;
                    }
                    crate::ledger::write_atomically(&path, &json)
                        .map_err(|error| format!("Could not save to {}: {error}", path.display()))
                })
            }
            // Browser storage is JavaScript, which only runs on the page's own thread.
            #[cfg(target_family = "wasm")]
            Storage::Browser => cx.spawn(async move |_, _| {
                if let Some(previous) = previous {
                    previous.await;
                }
                crate::web_storage::save(json).await
            }),
        };
        self.pending_save = Some(cx.spawn(async move |this, cx| {
            let result = write.await;
            this.update(cx, |this, cx| {
                let storage_error = result.err().map(SharedString::from);
                if this.storage_error != storage_error {
                    this.storage_error = storage_error;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn render_summary(&self, layout: Layout) -> impl IntoElement {
        let balance = self.ledger.balance();
        let balance_color = if balance >= Cents(0) {
            theme::POSITIVE
        } else {
            theme::NEGATIVE
        };
        div()
            .flex()
            .gap(match layout {
                Layout::Wide => px(16.),
                Layout::Compact => px(8.),
            })
            .child(summary_card(
                "Money in",
                self.ledger.total_income(),
                theme::POSITIVE,
                layout,
            ))
            .child(summary_card(
                "Money out",
                self.ledger.total_expenses(),
                theme::NEGATIVE,
                layout,
            ))
            .child(summary_card("Left over", balance, balance_color, layout))
    }

    fn render_form(&self, layout: Layout, cx: &mut Context<Self>) -> impl IntoElement {
        let kind_toggle = div()
            .flex()
            .p_1()
            .gap_1()
            .rounded_md()
            .bg(rgb(theme::SURFACE_SUNKEN))
            .child(self.kind_button("kind-expense", "Expense", EntryKind::Expense, cx))
            .child(self.kind_button("kind-income", "Income", EntryKind::Income, cx));

        let categories = (self.entry_kind == EntryKind::Expense).then(|| {
            field(
                "Category",
                div().flex().flex_wrap().gap_2().children(
                    Category::ALL
                        .iter()
                        .map(|&category| self.category_chip(category, cx))
                        .collect::<Vec<_>>(),
                ),
            )
        });

        let error = self.form_error.clone().map(|error| {
            div()
                .debug_selector(|| "form-error".into())
                .text_sm()
                .text_color(rgb(theme::NEGATIVE))
                .child(error)
        });

        card("Add a transaction")
            .child(kind_toggle)
            .child(field("Description", self.description.clone()))
            .child(field("Amount ($)", self.amount.clone()))
            .children(categories)
            .children(error)
            .child(
                div()
                    .id("add-button")
                    .debug_selector(|| "add-button".into())
                    .flex()
                    .justify_center()
                    .py(match layout {
                        Layout::Wide => px(8.),
                        Layout::Compact => px(12.),
                    })
                    .rounded_md()
                    .bg(rgb(theme::ACCENT))
                    .hover(|style| style.bg(rgb(theme::ACCENT_HOVER)))
                    .cursor_pointer()
                    .text_color(rgb(theme::BACKGROUND))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(match layout {
                        Layout::Wide => "Add  (Enter)",
                        Layout::Compact => "Add",
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.submit(&Submit, window, cx)
                    })),
            )
    }

    fn kind_button(
        &self,
        id: &'static str,
        label: &'static str,
        entry_kind: EntryKind,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = self.entry_kind == entry_kind;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex_1()
            .flex()
            .justify_center()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .when(selected, |this| this.bg(rgb(theme::SURFACE_HOVER)))
            .text_color(rgb(if selected {
                theme::TEXT
            } else {
                theme::TEXT_MUTED
            }))
            .child(label)
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_entry_kind(entry_kind, cx)),
            )
    }

    fn category_chip(
        &self,
        category: Category,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected = self.category == category;
        let color = theme::category_color(category);
        div()
            .id(category.label())
            .debug_selector(move || format!("category-{}", category.label()))
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_full()
            .border_1()
            .border_color(rgb(if selected { color } else { theme::BORDER }))
            .when(selected, |this| this.bg(rgb(theme::SURFACE_HOVER)))
            .cursor_pointer()
            .text_sm()
            .child(div().size_2().rounded_full().bg(rgb(color)))
            .child(category.label())
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.set_category(category, cx)),
            )
    }

    fn render_breakdown(&self) -> impl IntoElement {
        let spending = self.ledger.spending_by_category();
        let total = self.ledger.total_expenses();
        let body = if spending.is_empty() {
            div()
                .text_sm()
                .text_color(rgb(theme::TEXT_MUTED))
                .child("Add an expense to see where your money goes.")
                .into_any_element()
        } else {
            let shares: Vec<(Category, Cents, f32)> = spending
                .into_iter()
                .map(|(category, amount)| {
                    (category, amount, amount.0 as f32 / total.0.max(1) as f32)
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .h(px(10.))
                        .w_full()
                        .gap(px(2.))
                        .rounded_full()
                        .overflow_hidden()
                        .children(shares.iter().map(|&(category, _, share)| {
                            div()
                                .h_full()
                                .w(relative(share))
                                .bg(rgb(theme::category_color(category)))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_5()
                        .gap_y_1()
                        .text_sm()
                        .children(shares.iter().map(|&(category, amount, share)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .size_2()
                                        .rounded_full()
                                        .bg(rgb(theme::category_color(category))),
                                )
                                .child(category.label())
                                .child(
                                    div()
                                        .text_color(rgb(theme::TEXT_MUTED))
                                        .child(format!("{amount} · {:.0}%", share * 100.)),
                                )
                        })),
                )
                .into_any_element()
        };
        card("Where it goes").child(body)
    }

    fn render_transactions(&self, layout: Layout, cx: &mut Context<Self>) -> impl IntoElement {
        // On a phone the whole page scrolls, so the list takes its full height.
        let list = div()
            .id("transactions")
            .flex()
            .flex_col()
            .when(layout == Layout::Wide, |list| {
                list.flex_1().min_h(px(0.)).overflow_y_scroll()
            });
        let list = if self.ledger.transactions().is_empty() {
            list.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child(match layout {
                        Layout::Wide => "No transactions yet. Add your first one on the left.",
                        Layout::Compact => "No transactions yet. Add your first one above.",
                    }),
            )
        } else {
            list.children(
                self.ledger
                    .transactions()
                    .iter()
                    .rev()
                    .map(|transaction| transaction_row(transaction, cx))
                    .collect::<Vec<_>>(),
            )
        };
        card("Transactions")
            .when(layout == Layout::Wide, |card| card.flex_1().min_h(px(0.)))
            .child(list)
    }
}

fn transaction_row(
    transaction: &Transaction,
    cx: &mut Context<BudgetView>,
) -> impl IntoElement + use<> {
    let id = transaction.id;
    let (tag, tag_color, sign, amount_color) = match transaction.kind {
        Kind::Income => ("Income", theme::POSITIVE, "+", theme::POSITIVE),
        Kind::Expense(category) => (
            category.label(),
            theme::category_color(category),
            "−",
            theme::TEXT,
        ),
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_2()
        .px_2()
        .rounded_md()
        .hover(|style| style.bg(rgb(theme::SURFACE_HOVER)))
        .child(div().size_2().rounded_full().bg(rgb(tag_color)))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .child(div().truncate().child(transaction.description.clone()))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::TEXT_MUTED))
                        .child(tag),
                ),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(amount_color))
                .child(format!("{sign}{}", transaction.amount)),
        )
        .child(
            div()
                .id(("delete", id.raw()))
                .debug_selector(move || format!("delete-{}", id.raw()))
                .px_2()
                .rounded_sm()
                .cursor_pointer()
                .text_color(rgb(theme::TEXT_MUTED))
                .hover(|style| {
                    style
                        .text_color(rgb(theme::NEGATIVE))
                        .bg(rgb(theme::SURFACE_SUNKEN))
                })
                .child("×")
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove(id, cx))),
        )
}

fn card(title: &'static str) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .rounded_lg()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::TEXT_MUTED))
                .child(title),
        )
}

fn field(label: &'static str, input: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::TEXT_MUTED))
                .child(label),
        )
        .child(
            div()
                .debug_selector(move || format!("field-{label}"))
                .child(input),
        )
}

fn summary_card(
    label: &'static str,
    amount: Cents,
    color: u32,
    layout: Layout,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap_1()
        .p(match layout {
            Layout::Wide => px(20.),
            Layout::Compact => px(12.),
        })
        .rounded_lg()
        .border_1()
        .border_color(rgb(theme::BORDER))
        .bg(rgb(theme::SURFACE))
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::TEXT_MUTED))
                .child(label),
        )
        .child(
            div()
                .map(|this| match layout {
                    Layout::Wide => this.text_2xl(),
                    Layout::Compact => this.text_base(),
                })
                .truncate()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(amount.to_string()),
        )
}

impl Render for BudgetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = Layout::for_window(window);
        let storage_error = self.storage_error.clone().map(|error| {
            div()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(rgb(theme::NEGATIVE))
                .text_sm()
                .text_color(rgb(theme::NEGATIVE))
                .child(error)
        });
        let header = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .child("Budget Tracker"),
            )
            .child(
                div()
                    .text_color(rgb(theme::TEXT_MUTED))
                    .child("Track what comes in and what goes out."),
            );

        let root = div()
            .key_context("BudgetView")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            .size_full()
            .bg(rgb(theme::BACKGROUND))
            .text_color(rgb(theme::TEXT))
            .text_size(px(15.));

        match layout {
            Layout::Wide => root
                .flex()
                .flex_col()
                .gap_5()
                .p_6()
                .child(header)
                .children(storage_error)
                .child(self.render_summary(layout))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h(px(0.))
                        .gap_5()
                        .child(
                            div()
                                .id("form-column")
                                .w(px(380.))
                                .flex_none()
                                .overflow_y_scroll()
                                .child(self.render_form(layout, cx)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap_5()
                                .child(self.render_breakdown())
                                .child(self.render_transactions(layout, cx)),
                        ),
                )
                .into_any_element(),
            // One column that scrolls as a whole, like a phone app.
            Layout::Compact => root
                .id("page")
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .p_4()
                        .pb_8()
                        .child(header)
                        .children(storage_error)
                        .child(self.render_summary(layout))
                        .child(self.render_form(layout, cx))
                        .child(self.render_breakdown())
                        .child(self.render_transactions(layout, cx)),
                )
                .into_any_element(),
        }
    }
}

impl Focusable for BudgetView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    fn open(
        cx: &mut TestAppContext,
        storage: Storage,
    ) -> (Entity<BudgetView>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let (view, cx) = cx.add_window_view(|window, cx| {
            BudgetView::new(Ledger::default(), storage, None, window, cx)
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("nothing on screen is named {selector}"));
        cx.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    fn add(cx: &mut VisualTestContext, description: &str, amount: &str) {
        cx.simulate_input(description);
        cx.simulate_keystrokes("tab");
        cx.simulate_input(amount);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }

    #[gpui::test]
    fn typing_an_expense_and_pressing_enter_adds_it(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Storage::Memory);
        click(cx, "category-School");
        click(cx, "field-Description");
        add(cx, "Calculator", "$24.99");

        view.read_with(cx, |view, cx| {
            let [transaction] = view.ledger().transactions() else {
                panic!(
                    "expected one transaction, got {:?}",
                    view.ledger().transactions()
                );
            };
            assert_eq!(transaction.description, "Calculator");
            assert_eq!(transaction.amount, Cents(2499));
            assert_eq!(transaction.kind, Kind::Expense(Category::School));
            assert_eq!(view.description.read(cx).text(), "");
            assert_eq!(view.amount.read(cx).text(), "");
            assert_eq!(view.ledger().balance(), Cents(-2499));
        });

        // Focus returns to the description field, ready for the next entry.
        add(cx, "", "3");
        view.read_with(cx, |view, _| {
            let descriptions: Vec<_> = view
                .ledger()
                .transactions()
                .iter()
                .map(|t| t.description.as_str())
                .collect();
            assert_eq!(descriptions, ["Calculator", "School"]);
        });
    }

    #[gpui::test]
    fn income_hides_categories_and_raises_the_balance(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Storage::Memory);
        assert!(cx.debug_bounds("category-Food").is_some());
        click(cx, "kind-income");
        assert!(cx.debug_bounds("category-Food").is_none());

        click(cx, "field-Description");
        add(cx, "Paycheck", "1,250");
        view.read_with(cx, |view, _| {
            assert_eq!(view.ledger().total_income(), Cents(125_000));
            assert_eq!(view.ledger().transactions()[0].kind, Kind::Income);
        });
    }

    #[gpui::test]
    fn a_bad_amount_shows_an_error_and_keeps_what_was_typed(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Storage::Memory);
        click(cx, "field-Description");
        add(cx, "Snacks", "ten dollars");

        assert!(cx.debug_bounds("form-error").is_some());
        view.read_with(cx, |view, cx| {
            assert!(view.ledger().transactions().is_empty());
            assert_eq!(view.description.read(cx).text(), "Snacks");
            assert_eq!(view.amount.read(cx).text(), "ten dollars");
        });

        // Fixing the amount and submitting again succeeds and clears the error.
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input("10");
        click(cx, "add-button");
        assert!(cx.debug_bounds("form-error").is_none());
        view.read_with(cx, |view, _| {
            assert_eq!(view.ledger().total_expenses(), Cents(1000));
        });
    }

    #[gpui::test]
    fn delete_button_removes_a_transaction(cx: &mut TestAppContext) {
        let (view, cx) = open(cx, Storage::Memory);
        click(cx, "field-Description");
        add(cx, "Bus", "2.75");
        click(cx, "delete-0");
        view.read_with(cx, |view, _| {
            assert!(view.ledger().transactions().is_empty())
        });
    }

    #[gpui::test]
    fn changes_are_saved_to_disk(cx: &mut TestAppContext) {
        let directory =
            std::env::temp_dir().join(format!("budget_tracker_view_test_{}", std::process::id()));
        let path = directory.join("ledger.json");
        let (view, cx) = open(cx, Storage::File(path.clone()));

        click(cx, "field-Description");
        add(cx, "Rent", "800");
        add(cx, "Lunch", "12.40");
        let in_memory = view.read_with(cx, |view, _| view.ledger().clone());
        assert_eq!(Ledger::load(&path).unwrap(), in_memory);

        click(cx, "delete-0");
        let in_memory = view.read_with(cx, |view, _| view.ledger().clone());
        assert_eq!(in_memory.transactions().len(), 1);
        assert_eq!(Ledger::load(&path).unwrap(), in_memory);

        std::fs::remove_dir_all(&directory).unwrap();
    }
}
