use paseo_native_protocol::{Value, question_answers, questions, text};

#[derive(Clone, Debug)]
pub(super) struct Answer {
    pub data: Value,
    pub selected: Vec<usize>,
    pub text: String,
}
impl Answer {
    pub fn shows_text(&self) -> bool {
        self.data["allowOther"] == true
            || self.data["options"].as_array().is_some_and(Vec::is_empty)
    }
    pub fn answered(&self) -> bool {
        !self.selected.is_empty()
            || self.shows_text()
                && (!self.text.trim().is_empty() || self.data["allowEmpty"] == true)
    }
}
#[derive(Clone, Debug)]
pub(super) struct Model {
    pub questions: Vec<Answer>,
    pub active: usize,
}
#[derive(Debug, PartialEq)]
pub(super) enum Primary {
    Next,
    Submit,
}
impl Model {
    pub fn new(input: &Value) -> Option<Self> {
        Some(Self {
            questions: questions(input)?
                .into_iter()
                .map(|data| Answer {
                    data,
                    selected: Vec::new(),
                    text: String::new(),
                })
                .collect(),
            active: 0,
        })
    }
    pub fn select(&mut self, index: usize) {
        if index < self.questions.len() {
            self.active = index;
        }
    }
    pub fn toggle(&mut self, index: usize, option: usize) {
        let Some(q) = self.questions.get_mut(index) else {
            return;
        };
        if !q.data["options"]
            .as_array()
            .is_some_and(|options| option < options.len())
        {
            return;
        }
        if let Some(at) = q.selected.iter().position(|i| *i == option) {
            q.selected.remove(at);
        } else {
            if q.data["multiSelect"] != true {
                q.selected.clear();
            }
            q.selected.push(option);
        }
        if q.data["multiSelect"] != true {
            q.text.clear();
        }
    }
    pub fn set_text(&mut self, index: usize, value: String) {
        let Some(q) = self.questions.get_mut(index) else {
            return;
        };
        if !q.shows_text() {
            return;
        }
        if q.data["multiSelect"] != true && !value.is_empty() {
            q.selected.clear();
        }
        q.text = value;
    }
    pub fn is_last(&self) -> bool {
        self.active + 1 == self.questions.len()
    }
    pub fn can_primary(&self) -> bool {
        if self.is_last() {
            self.questions.iter().all(Answer::answered)
        } else {
            self.questions[self.active].answered()
        }
    }
    pub fn primary(&mut self) -> Option<Primary> {
        if !self.can_primary() {
            return None;
        }
        if self.is_last() {
            Some(Primary::Submit)
        } else {
            self.active += 1;
            Some(Primary::Next)
        }
    }
    pub fn answers(&self) -> Result<Value, String> {
        question_answers(
            &self
                .questions
                .iter()
                .map(|q| q.data.clone())
                .collect::<Vec<_>>(),
            &self
                .questions
                .iter()
                .map(|q| q.selected.clone())
                .collect::<Vec<_>>(),
            &self
                .questions
                .iter()
                .map(|q| q.text.clone())
                .collect::<Vec<_>>(),
        )
    }
    pub fn empty_on_dismiss(&self) -> bool {
        self.questions.iter().all(|q| {
            q.data["allowEmpty"] == true && q.data["options"].as_array().is_some_and(Vec::is_empty)
        })
    }
    pub fn dismiss_label(&self) -> &str {
        self.questions
            .iter()
            .map(|q| text(&q.data, "dismissLabel"))
            .find(|s| !s.is_empty())
            .unwrap_or("关闭")
    }
}

#[cfg(test)]
mod tests {
    use super::{Model, Primary};
    use paseo_native_protocol::json;
    #[test]
    fn explicit_next_preserves_answers_and_submission_only_happens_at_the_end() {
        let mut form=Model::new(&json!({"questions":[
            {"header":"Language","question":"Choose language","options":[{"label":"Rust"},{"label":"Go"}]},
            {"header":"Scope","question":"Choose scope","options":[{"label":"UI"}]}]})).unwrap();
        assert_eq!(form.primary(), None);
        form.toggle(0, 0);
        assert_eq!(form.active, 0);
        assert_eq!(form.primary(), Some(Primary::Next));
        assert_eq!(form.active, 1);
        assert_eq!(form.primary(), None);
        form.toggle(1, 0);
        form.select(0);
        assert!(form.questions[0].answered());
        assert_eq!(form.primary(), Some(Primary::Next));
        assert_eq!(form.primary(), Some(Primary::Submit));
        assert_eq!(
            form.answers().unwrap(),
            json!({"Language":"Rust","Scope":"UI"})
        );
    }
    fn editable(multi: bool) -> Model {
        Model::new(&json!({"questions":[{"header":"Answer","question":"Pick","options":[{"label":"Rust"},{"label":"Go"}],"multiSelect":multi,"allowOther":true}]})).unwrap()
    }
    #[test]
    fn single_selection_and_custom_text_replace_each_other_without_auto_submission() {
        let mut form = editable(false);
        form.toggle(0, 0);
        assert_eq!(form.active, 0);
        form.set_text(0, "custom".into());
        assert!(form.questions[0].selected.is_empty());
        assert_eq!(form.answers().unwrap(), json!({"Answer":"custom"}));
        form.toggle(0, 1);
        assert!(form.questions[0].text.is_empty());
        assert_eq!(form.answers().unwrap(), json!({"Answer":"Go"}));
        form.toggle(0, 1);
        assert!(!form.can_primary());
    }
    #[test]
    fn multi_selection_keeps_custom_text_and_checked_options() {
        let mut form = editable(true);
        form.toggle(0, 0);
        form.set_text(0, "custom".into());
        form.toggle(0, 1);
        assert_eq!(
            form.answers().unwrap(),
            json!({"Answer":"Rust, Go, custom"})
        );
        form.toggle(0, 0);
        assert_eq!(form.answers().unwrap(), json!({"Answer":"Go, custom"}));
    }
    #[test]
    fn jumping_to_last_question_cannot_skip_required_answers() {
        let mut form = Model::new(&json!({"questions":[
            {"header":"Required","question":"First","options":[{"label":"Yes"}]},
            {"header":"Optional","question":"Last","options":[],"allowEmpty":true}]}))
        .unwrap();
        form.select(1);
        assert!(!form.can_primary());
        assert_eq!(form.primary(), None);
        form.select(0);
        form.toggle(0, 0);
        assert_eq!(form.primary(), Some(Primary::Next));
        assert_eq!(form.primary(), Some(Primary::Submit));
    }
    #[test]
    fn empty_free_text_questions_and_dismiss_match_original_semantics() {
        let form=Model::new(&json!({"questions":[{"header":"Note","question":"Optional note","options":[],"allowEmpty":true,"dismissLabel":"稍后"}]})).unwrap();
        assert!(form.can_primary() && form.empty_on_dismiss());
        assert_eq!(form.dismiss_label(), "稍后");
        assert_eq!(form.answers().unwrap(), json!({"Note":""}));
        let required = editable(false);
        assert!(!required.empty_on_dismiss());
        assert_eq!(required.dismiss_label(), "关闭");
        let hidden=Model::new(&json!({"questions":[{"header":"Pick","question":"Required choice","options":[{"label":"Yes"}],"allowEmpty":true}]})).unwrap();
        assert!(!hidden.can_primary());
    }
    #[test]
    fn independent_requests_keep_their_own_answers_and_reopening_is_empty() {
        let mut first = editable(false);
        let mut second = editable(false);
        first.toggle(0, 0);
        second.set_text(0, "second request".into());
        assert_eq!(first.answers().unwrap(), json!({"Answer":"Rust"}));
        assert_eq!(
            second.answers().unwrap(),
            json!({"Answer":"second request"})
        );
        assert!(!editable(false).can_primary());
    }
    #[test]
    fn whitespace_and_invalid_payloads_do_not_enable_submit() {
        let mut form = editable(false);
        form.set_text(0, "   ".into());
        assert!(!form.can_primary());
        assert!(Model::new(&json!({"questions":[]})).is_none());
        assert!(Model::new(&json!({"questions":[{"header":"Missing question"}]})).is_none());
    }
}
