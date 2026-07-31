use eframe::egui;

use crate::audio::SystemSpeaker;
use crate::catalog::CourseCatalog;
use crate::catalog_stories::curated_paragraph_ranges;
use crate::course::{CoursePack, Lesson};
use crate::display_text::safe_ipa;
use crate::engine::{LearningSession, Phase};
use crate::practice::due_practice_session;
use crate::progress_store::ProgressStore;
use crate::translation::TranslationGuide;
use crate::validator::tokenize;

const BACKGROUND: egui::Color32 = egui::Color32::from_rgb(15, 23, 42);
const SURFACE: egui::Color32 = egui::Color32::from_rgb(30, 41, 59);
const TEXT: egui::Color32 = egui::Color32::from_rgb(241, 245, 249);
const MUTED: egui::Color32 = egui::Color32::from_rgb(148, 163, 184);
const ACCENT: egui::Color32 = egui::Color32::from_rgb(45, 212, 191);
const ACCENT_SOFT: egui::Color32 = egui::Color32::from_rgb(20, 78, 82);

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::LearnWords => "新词学习",
        Phase::Recognition => "词义识别",
        Phase::Listening => "听音识词",
        Phase::Sentences => "句子训练",
        Phase::Reading => "情境阅读",
        Phase::Comprehension => "阅读理解",
        Phase::Complete => "完成本课",
    }
}

fn phase_step(phase: Phase) -> usize {
    match phase {
        Phase::LearnWords => 0,
        Phase::Recognition => 1,
        Phase::Listening => 2,
        Phase::Sentences => 3,
        Phase::Reading => 4,
        Phase::Comprehension => 5,
        Phase::Complete => 6,
    }
}

fn content_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
        .corner_radius(egui::CornerRadius::same(18))
        .inner_margin(egui::Margin::same(24))
}
fn primary_button(label: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    egui::Button::new(label)
        .fill(ACCENT)
        .corner_radius(egui::CornerRadius::same(10))
        .min_size(egui::vec2(128.0, 40.0))
}

fn audio_button(label: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    egui::Button::new(label)
        .fill(ACCENT_SOFT)
        .stroke(egui::Stroke::new(1.0, ACCENT))
        .corner_radius(egui::CornerRadius::same(10))
        .min_size(egui::vec2(128.0, 40.0))
}

fn activity_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BACKGROUND)
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(18))
}

fn phase_title(phase: Phase, reading_title: &str) -> String {
    match phase {
        Phase::LearnWords => "认识今日新词".to_owned(),
        Phase::Recognition => "确认核心词义".to_owned(),
        Phase::Listening => "听音识词".to_owned(),
        Phase::Sentences => "在句子中掌握用法".to_owned(),
        Phase::Reading => reading_title.to_owned(),
        Phase::Comprehension => "完成阅读理解".to_owned(),
        Phase::Complete => "本课学习完成".to_owned(),
    }
}

pub struct LexiPathApp {
    course: CoursePack,
    session: LearningSession,
    active_review_id: Option<u64>,
    progress: Option<ProgressStore>,
    speaker: SystemSpeaker,
    translations: TranslationGuide,
    status: String,
    course_finished: bool,
    listening_answer: String,
    selected_reading_sentence: Option<usize>,
}

impl LexiPathApp {
    pub fn new(context: &eframe::CreationContext<'_>, course: CoursePack) -> Self {
        crate::fonts::install(&context.egui_ctx);
        let translations = TranslationGuide::new(&course);
        let first = course
            .first_lesson()
            .expect("validated course must contain a lesson")
            .clone();
        let mut progress = ProgressStore::open().ok();

        if let Some(store) = &mut progress {
            if store.current_lesson_id().is_none() && !store.data.course_complete {
                let _ = store.set_current_lesson_id(&first.id);
            }
        }

        let mut app = Self {
            course,
            session: LearningSession::new(first),
            active_review_id: None,
            progress,
            speaker: SystemSpeaker,
            translations,
            status: "按固定顺序完成学习。到期复习优先于新课。".to_owned(),
            course_finished: false,
            listening_answer: String::new(),
            selected_reading_sentence: None,
        };
        app.load_next_available();
        app
    }

    pub fn lesson_count(&self) -> usize {
        self.course.lesson_count()
    }

    pub fn current_lesson_number(&self) -> usize {
        self.lesson_number_by_id(&self.session.lesson().id)
            .unwrap_or(1)
    }

    pub fn current_lesson_label(&self) -> String {
        let number = self.current_lesson_number();
        format!(
            "第 {number} / {} 课：{}",
            self.lesson_count(),
            self.session.lesson().title
        )
    }

    pub fn continue_after_daily_limit(&mut self) {
        if let Some(store) = &mut self.progress {
            if let Err(error) = store.enable_manual_new_units_today() {
                self.status = format!("保存手动进入下一天失败：{error}");
                return;
            }
        }
        self.load_next_available();
        self.status = "已手动进入下一天/后续新课；到期复习仍会优先。".to_owned();
    }

    pub fn jump_relative_lesson(&mut self, offset: isize) -> Result<String, String> {
        let total = self.lesson_count();
        if total == 0 {
            return Err("课程为空，无法切换进度。".to_owned());
        }
        let current = self.current_lesson_number();
        let target = if offset < 0 {
            current.saturating_sub(offset.unsigned_abs())
        } else {
            current.saturating_add(offset as usize)
        }
        .clamp(1, total);
        self.jump_to_lesson_number(target)
    }

    pub fn jump_to_lesson_number(&mut self, number: usize) -> Result<String, String> {
        let total = self.lesson_count();
        if total == 0 {
            return Err("课程为空，无法切换进度。".to_owned());
        }
        let target = number.clamp(1, total);
        let lesson = self
            .lesson_by_number(target)
            .ok_or_else(|| format!("找不到第 {target} 课。"))?
            .clone();

        if let Some(store) = &mut self.progress {
            store.data.current_lesson_id = Some(lesson.id.clone());
            store.data.course_complete = false;
            store
                .enable_manual_new_units_today()
                .map_err(|error| format!("保存进度切换失败：{error}"))?;
        }

        self.session = LearningSession::new(lesson.clone());
        self.active_review_id = None;
        self.course_finished = false;
        self.status = format!("已切换到第 {target} / {total} 课：{}。", lesson.title);
        Ok(self.status.clone())
    }

    fn lesson_by_number(&self, number: usize) -> Option<&Lesson> {
        if number == 0 {
            return None;
        }
        self.course
            .stages
            .iter()
            .flat_map(|stage| stage.lessons.iter())
            .nth(number - 1)
    }

    fn lesson_number_by_id(&self, lesson_id: &str) -> Option<usize> {
        self.course
            .stages
            .iter()
            .flat_map(|stage| stage.lessons.iter())
            .position(|lesson| lesson.id == lesson_id)
            .map(|index| index + 1)
    }

    fn current_stage_title(&self) -> &str {
        let lesson_id = &self.session.lesson().id;
        self.course
            .stages
            .iter()
            .find(|stage| stage.lessons.iter().any(|lesson| &lesson.id == lesson_id))
            .map(|stage| stage.title.as_str())
            .unwrap_or("固定课程")
    }

    fn show_course_header(&self, ui: &mut egui::Ui) {
        let lesson = self.session.lesson();
        let phase = self.session.phase();
        let step = phase_step(phase);

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&self.course.title)
                    .size(13.0)
                    .color(ACCENT),
            );
            ui.separator();
            ui.label(
                egui::RichText::new(self.current_stage_title())
                    .size(13.0)
                    .color(MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "第 {} / {} 课",
                        self.current_lesson_number(),
                        self.lesson_count()
                    ))
                    .size(13.0)
                    .color(MUTED),
                );
            });
        });
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(format!("今日任务 · {}", phase_name(phase)))
                .size(12.0)
                .color(ACCENT),
        );
        ui.heading(
            egui::RichText::new(phase_title(phase, &lesson.reading.title))
                .size(26.0)
                .color(TEXT),
        );
        ui.label(
            egui::RichText::new(format!(
                "{}  ·  {} 个新词  ·  {} 个句型  ·  {} 句阅读",
                lesson.title,
                lesson.new_words.len(),
                lesson.sentences.len(),
                lesson.reading.sentences.len()
            ))
            .size(13.0)
            .color(MUTED),
        );
        ui.add_space(10.0);
        let progress_width = ui.available_width();
        ui.add(
            egui::ProgressBar::new((step + 1) as f32 / 7.0)
                .desired_width(progress_width)
                .fill(ACCENT)
                .text(format!("学习进度 {} / 7", step + 1)),
        );
        ui.add_space(14.0);
        ui.separator();
        ui.add_space(14.0);
    }

    fn load_next_available(&mut self) {
        if let Some(review) = self
            .progress
            .as_ref()
            .and_then(|store| store.next_due_review())
            .cloned()
        {
            if let Some(lesson) = self.course.lesson_by_id(&review.lesson_id) {
                self.session = due_practice_session(lesson.clone());
                self.active_review_id = Some(review.id);
                self.course_finished = false;
                self.status = format!("正在完成第 {} 次到期复习。", review.step + 1);
                return;
            }
        }

        let course_complete = self
            .progress
            .as_ref()
            .map(|store| store.data.course_complete)
            .unwrap_or(false);
        if course_complete {
            self.course_finished = true;
            self.active_review_id = None;
            self.status = "主课程已完成，当前没有到期复习。".to_owned();
            return;
        }

        let lesson_id = self
            .progress
            .as_ref()
            .and_then(|store| store.current_lesson_id())
            .map(str::to_owned)
            .or_else(|| self.course.first_lesson().map(|lesson| lesson.id.clone()));

        if let Some(lesson) = lesson_id
            .as_deref()
            .and_then(|id| self.course.lesson_by_id(id))
        {
            self.session = LearningSession::new(lesson.clone());
            self.active_review_id = None;
            self.course_finished = false;
            self.status = if lesson.is_stage_assessment() {
                "Ogden 已学完。完成阶段总结长文和理解测试后才能进入 Oxford。".to_owned()
            } else {
                "开始当前固定课程。".to_owned()
            };
        }
    }

    fn commit_and_continue(&mut self) {
        let lesson_id = self.session.lesson().id.clone();
        let accuracy = self.session.first_attempt_accuracy();

        if let Some(store) = &mut self.progress {
            if let Some(review_id) = self.active_review_id.take() {
                if let Err(error) = store.complete_review(review_id, accuracy) {
                    self.status = format!("保存复习失败：{error}");
                    return;
                }
            } else {
                if let Err(error) = store.complete_lesson(&lesson_id, accuracy) {
                    self.status = format!("保存课程失败：{error}");
                    return;
                }

                if let Some(next) = self.course.next_lesson(&lesson_id) {
                    if let Err(error) = store.set_current_lesson_id(&next.id) {
                        self.status = format!("保存下一课失败：{error}");
                        return;
                    }
                } else {
                    store.data.current_lesson_id = None;
                    store.data.course_complete = true;
                    if let Err(error) = store.save() {
                        self.status = format!("保存课程完成状态失败：{error}");
                        return;
                    }
                }
            }
        }

        self.load_next_available();
    }

    fn speak(&mut self, text: &str) {
        match self.speaker.speak(text) {
            Ok(()) => self.status = "正在播放英文。".to_owned(),
            Err(error) => self.status = error,
        }
    }

    fn show_learn_words(&mut self, ui: &mut egui::Ui) {
        let Some(word) = self.session.current_word().cloned() else {
            return;
        };
        ui.label(egui::RichText::new("词汇卡片").size(13.0).color(ACCENT));
        ui.add_space(4.0);
        egui::Frame::new()
            .fill(ACCENT_SOFT)
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.heading(egui::RichText::new(&word.text).size(36.0).color(TEXT));
                ui.label(
                    egui::RichText::new(safe_ipa(&word.ipa))
                        .size(22.0)
                        .color(ACCENT),
                );
                ui.label(egui::RichText::new(&word.meaning).size(19.0).color(TEXT));
            });
        ui.add_space(14.0);
        if ui.add(audio_button("▶  播放单词")).clicked() {
            self.speak(&word.text);
            self.session.mark_word_audio_played();
        }
        let phrase_translation = self
            .translations
            .sentence(self.session.lesson(), &word.phrase)
            .trim_end_matches(|character| matches!(character, '。' | '！' | '？' | '.' | '!' | '?'))
            .to_owned();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("词组：{}", word.phrase));
            if ui.small_button("▶").clicked() {
                self.speak(&word.phrase);
            }
        });
        ui.label(
            egui::RichText::new(format!("中文：{phrase_translation}"))
                .size(17.0)
                .weak(),
        );
        ui.add_space(3.0);

        let example_translation = self.translations.example(&word);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("例句：{}", word.example));
            if ui.small_button("▶").clicked() {
                self.speak(&word.example);
            }
        });
        ui.label(
            egui::RichText::new(format!("中文：{example_translation}"))
                .size(17.0)
                .color(MUTED),
        );
        let enabled = self.session.can_advance_word();
        if ui
            .add_enabled(enabled, primary_button("继续学习"))
            .clicked()
        {
            self.session.advance_word();
        }
        if !enabled {
            ui.label(egui::RichText::new("播放单词发音后才能继续。").color(MUTED));
        }
    }

    fn show_recognition(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.session.current_mastery_index() else {
            return;
        };
        let word = self.session.lesson().new_words[index].clone();
        let Some((options, correct)) = self.session.recognition_options() else {
            return;
        };
        ui.label(egui::RichText::new("核心含义").size(13.0).color(ACCENT));
        ui.add_space(4.0);
        activity_frame().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.heading(egui::RichText::new(&word.text).size(34.0).color(TEXT));
                ui.label(egui::RichText::new("选择最符合当前词义的选项").color(MUTED));
            });
        });
        ui.add_space(8.0);
        self.show_answer_buttons(ui, options, correct, true);
    }

    fn show_listening(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.session.current_mastery_index() else {
            return;
        };
        let text = self.session.lesson().new_words[index].text.clone();
        ui.label(egui::RichText::new("听力训练").size(13.0).color(ACCENT));
        ui.add_space(4.0);
        activity_frame().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new("先听，再写出你听到的单词").color(MUTED));
                ui.add_space(8.0);
                if ui.add(audio_button("▶  播放音频")).clicked() {
                    self.speak(&text);
                    self.session.mark_current_audio_played();
                }
            });
        });
        let enabled = self.session.current_audio_played();
        ui.add_space(8.0);
        ui.add_enabled(
            enabled,
            egui::TextEdit::singleline(&mut self.listening_answer)
                .hint_text("输入英文单词")
                .desired_width(ui.available_width()),
        );
        if ui
            .add_enabled(enabled, primary_button("提交答案"))
            .clicked()
        {
            if self.listening_answer.trim().is_empty() {
                self.status = "请输入听到的英文词。".to_owned();
                return;
            }
            let answer = self.listening_answer.clone();
            let result = self.session.answer_current_text(&answer);
            self.listening_answer.clear();
            self.status = if result.correct {
                "正确。".to_owned()
            } else {
                format!("错误：正确答案是「{}」。该项目仍留在待掌握队列。", text)
            };
        }
        if !enabled {
            ui.label(egui::RichText::new("请先播放当前英文。").color(MUTED));
        }
    }

    fn show_sentences(&mut self, ui: &mut egui::Ui) {
        let Some(sentence) = self.session.current_sentence().cloned() else {
            return;
        };
        let Some((options, correct)) = self.session.sentence_options() else {
            return;
        };
        ui.label(egui::RichText::new("句子训练").size(13.0).color(ACCENT));
        ui.add_space(4.0);
        activity_frame().show(ui, |ui| {
            ui.heading(egui::RichText::new(&sentence.text).size(25.0).color(TEXT));
            ui.add_space(8.0);
            if ui.add(audio_button("▶  播放句子")).clicked() {
                self.speak(&sentence.text);
                self.session.mark_current_audio_played();
            }
        });
        ui.add_space(8.0);
        self.show_answer_buttons(ui, options, correct, self.session.current_audio_played());
    }

    fn show_reading(&mut self, ui: &mut egui::Ui) {
        let lesson = self.session.lesson().clone();
        let is_assessment = lesson.is_stage_assessment();
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("阅读工作台").size(13.0).color(ACCENT));
            ui.separator();
            ui.label(
                egui::RichText::new(if is_assessment {
                    "分段通读 · 逐句翻译 · 全文朗读"
                } else {
                    "点击句子查看翻译 · 支持单句朗读"
                })
                .color(MUTED),
            );
        });
        if is_assessment {
            let word_count = tokenize(&lesson.full_reading_text()).len();
            ui.label(format!(
                "Ogden 阶段结业阅读：约 {word_count} 词，{} 道理解题。全文只使用已经学过的词。",
                lesson.reading.questions.len()
            ));
            ui.label(
                egui::RichText::new("建议先分段通读，再播放全文，最后进入理解测试。").color(MUTED),
            );
        }
        ui.add_space(8.0);
        ui.separator();

        ui.scope(|ui| {
            if is_assessment {
                for (index, sentence) in lesson.reading.sentences.iter().enumerate() {
                    if index % 12 == 0 {
                        if index > 0 {
                            ui.add_space(10.0);
                        }
                        ui.strong(format!("第 {} 段", index / 12 + 1));
                    }
                    let translation = self.translations.sentence(&lesson, sentence);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("▶").clicked() {
                            self.speak(sentence);
                        }
                        ui.label(egui::RichText::new(sentence).size(19.0));
                    });
                    ui.label(egui::RichText::new(translation).size(16.0).weak());
                    ui.add_space(5.0);
                }
            } else {
                let ranges = curated_paragraph_ranges(&lesson.id, lesson.reading.sentences.len());
                for (paragraph_index, (start, end)) in ranges.iter().enumerate() {
                    egui::Frame::new()
                        .fill(BACKGROUND)
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(egui::Margin::same(12))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(format!("第 {} 段", paragraph_index + 1))
                                    .size(12.0)
                                    .color(ACCENT),
                            );
                            ui.add_space(4.0);
                            for index in *start..*end {
                                let sentence = &lesson.reading.sentences[index];
                                let selected = self.selected_reading_sentence == Some(index);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{:02}", index + 1))
                                            .size(12.0)
                                            .color(MUTED),
                                    );
                                    if ui.small_button("▶").clicked() {
                                        self.speak(sentence);
                                    }
                                    if ui
                                        .selectable_label(
                                            selected,
                                            egui::RichText::new(sentence).size(18.0),
                                        )
                                        .clicked()
                                    {
                                        self.selected_reading_sentence = Some(index);
                                    }
                                });
                                if selected {
                                    let translation = self.translations.sentence(&lesson, sentence);
                                    ui.label(
                                        egui::RichText::new(format!("译文：{translation}"))
                                            .size(16.0)
                                            .color(MUTED),
                                    );
                                }
                                if index + 1 < *end {
                                    ui.add_space(6.0);
                                }
                            }
                        });
                    if paragraph_index + 1 < ranges.len() {
                        ui.add_space(8.0);
                    }
                }
            }
        });

        ui.add_space(8.0);
        ui.separator();
        let next_label = if is_assessment {
            "进入阶段结业测试"
        } else {
            "进入阅读理解"
        };
        ui.horizontal_wrapped(|ui| {
            if ui.add(audio_button("▶  播放全文")).clicked() {
                self.speak(&lesson.full_reading_text());
                self.session.mark_reading_audio_played();
            }
            let enabled = self.session.reading_audio_played();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(enabled, primary_button(next_label))
                    .clicked()
                {
                    self.session.finish_reading();
                }
            });
        });
        let enabled = self.session.reading_audio_played();
        if !enabled {
            ui.label(egui::RichText::new("必须至少播放一次全文。").color(MUTED));
        }
    }

    fn show_comprehension(&mut self, ui: &mut egui::Ui) {
        let Some(question) = self.session.current_question().cloned() else {
            return;
        };
        ui.label(
            egui::RichText::new(if self.session.lesson().is_stage_assessment() {
                "阶段结业测试"
            } else {
                "理解检查"
            })
            .size(13.0)
            .color(ACCENT),
        );
        ui.add_space(4.0);
        activity_frame().show(ui, |ui| {
            ui.label(egui::RichText::new(&question.prompt).size(22.0).color(TEXT));
        });
        ui.add_space(8.0);
        for (index, option) in question.options.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("▶").clicked() {
                    self.speak(option);
                }
                let option_width = ui.available_width();
                let option_label = format!("{}  {option}", (b'A' + index as u8) as char);
                if ui
                    .add(
                        egui::Button::new(option_label)
                            .corner_radius(egui::CornerRadius::same(10))
                            .min_size(egui::vec2(option_width, 44.0)),
                    )
                    .clicked()
                {
                    let result = self
                        .session
                        .answer_current(index, question.correct_index);
                    self.status = if result.correct {
                        "正确。".to_owned()
                    } else {
                        format!(
                            "错误：你选择了「{}」。正确答案是「{}」。本题会重新出现，不能带错通过。",
                            option, question.options[question.correct_index]
                        )
                    };
                }
            });
        }
    }

    fn show_answer_buttons(
        &mut self,
        ui: &mut egui::Ui,
        options: Vec<String>,
        correct_index: usize,
        enabled: bool,
    ) {
        let correct_text = options.get(correct_index).cloned().unwrap_or_default();
        for (index, option) in options.into_iter().enumerate() {
            let option_width = ui.available_width();
            let option_label = format!("{}  {option}", (b'A' + index as u8) as char);
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(option_label)
                        .min_size(egui::vec2(option_width, 44.0))
                        .corner_radius(egui::CornerRadius::same(10)),
                )
                .clicked()
            {
                let result = self.session.answer_current(index, correct_index);
                self.status = if result.correct {
                    "正确。".to_owned()
                } else {
                    format!(
                        "错误：你选择了「{}」。正确答案是「{}」。该项目仍留在待掌握队列。",
                        option, correct_text
                    )
                };
            }
        }
        if !enabled {
            ui.label(egui::RichText::new("请先播放当前英文。").color(MUTED));
        }
    }

    fn show_complete(&mut self, ui: &mut egui::Ui) {
        let is_assessment = self.session.lesson().is_stage_assessment();
        ui.label(egui::RichText::new("学习成果").size(13.0).color(ACCENT));
        ui.heading(egui::RichText::new(if is_assessment {
            "Ogden 阶段总结阅读已通过"
        } else {
            "本课练习已全部掌握"
        }));
        ui.add_space(8.0);
        let accuracy = self.session.first_attempt_accuracy();
        let progress_width = ui.available_width();
        ui.add(
            egui::ProgressBar::new(accuracy)
                .desired_width(progress_width)
                .fill(ACCENT)
                .text(format!("首次作答正确率 {:.0}%", accuracy * 100.0)),
        );
        ui.add_space(14.0);
        let button = if is_assessment {
            "完成并解锁 Oxford"
        } else {
            "保存并继续固定计划"
        };
        if ui.add(primary_button(button)).clicked() {
            self.commit_and_continue();
        }
    }

    fn show_finished(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("✓").size(38.0).color(ACCENT));
        ui.heading("当前计划已完成");
        ui.label(
            egui::RichText::new("现在没有到期复习。新的复习到期后，重新打开软件即可继续。")
                .color(MUTED),
        );
    }
}

impl eframe::App for LexiPathApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        egui::TopBottomPanel::bottom("status")
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(22, 9)),
            )
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("●").size(9.0).color(ACCENT));
                    ui.label(egui::RichText::new(&self.status).size(13.0).color(MUTED));
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BACKGROUND))
            .show(context, |ui| {
                let target_width = if matches!(self.session.phase(), Phase::Reading) {
                    940.0
                } else {
                    780.0
                };
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let card_width = (ui.available_width() - 32.0).max(320.0).min(target_width);
                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            ui.set_width(card_width);
                            content_frame().show(ui, |ui| {
                                if self.course_finished {
                                    self.show_finished(ui);
                                    return;
                                }
                                self.show_course_header(ui);
                                match self.session.phase() {
                                    Phase::LearnWords => self.show_learn_words(ui),
                                    Phase::Recognition => self.show_recognition(ui),
                                    Phase::Listening => self.show_listening(ui),
                                    Phase::Sentences => self.show_sentences(ui),
                                    Phase::Reading => self.show_reading(ui),
                                    Phase::Comprehension => self.show_comprehension(ui),
                                    Phase::Complete => self.show_complete(ui),
                                }
                            });
                        });
                        ui.add_space(20.0);
                    });
            });
    }
}
