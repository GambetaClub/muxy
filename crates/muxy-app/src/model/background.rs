use gpui::Context;

use muxy_ui::tr;

use super::AppModel;

const LOGIN_ITEMS: &str = "x-apple.systempreferences:com.apple.LoginItems-Settings.extension";

impl AppModel {
    pub(crate) fn open_login_items(&mut self, cx: &mut Context<Self>) {
        let result = crate::opener::submit(|| crate::opener::open_url(LOGIN_ITEMS, None));
        match result {
            Ok(result) => cx
                .spawn(async move |model, cx| {
                    if let Ok(Err(error)) = result.recv().await {
                        let _ = model.update(cx, |model, cx| {
                            model.fail(
                                tr!("Could not open link: %@", error.to_string()).to_string(),
                                cx,
                            );
                        });
                    }
                })
                .detach(),
            Err(error) => self.fail(
                tr!("Could not open link: %@", error.to_string()).to_string(),
                cx,
            ),
        }
    }

    pub(super) fn explain_background_stop(&mut self, cx: &mut Context<Self>) {
        self.ask_dialog(
            self.window,
            async |parent, cx| crate::views::confirm::prompt_background_activity(parent, cx).await,
            |model, open, cx| {
                if open == Ok(true) {
                    model.open_login_items(cx);
                }
            },
            cx,
        );
    }
}
