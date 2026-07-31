use anyhow::Context;

use crate::course::{CoursePack, Lesson};

const EXTRA_LESSONS: &[&str] = &[
    include_str!("../assets/courses/foundation-002.json"),
    include_str!("../assets/courses/foundation-003.json"),
    include_str!("../assets/courses/foundation-004.json"),
    include_str!("../assets/courses/foundation-005.json"),
    include_str!("../assets/courses/foundation-006.json"),
    include_str!("../assets/courses/foundation-007.json"),
    include_str!("../assets/courses/foundation-008.json"),
    include_str!("../assets/courses/foundation-008b.json"),
    include_str!("../assets/courses/foundation-009.json"),
    include_str!("../assets/courses/foundation-010.json"),
    include_str!("../assets/courses/foundation-011.json"),
    include_str!("../assets/courses/foundation-012.json"),
    include_str!("../assets/courses/foundation-013.json"),
    include_str!("../assets/courses/foundation-014.json"),
];

const FOUNDATION_DISPLAY_TITLES: &[(&str, &str, &str)] = &[
    ("foundation-001", "人称与位置", "我在这里，你在那里"),
    ("foundation-002", "物品与颜色", "一本红色的书"),
    ("foundation-003", "大小与颜色", "大书与小书"),
    ("foundation-004", "人称与数量", "他有一个，她有两个"),
    ("foundation-005", "行动与时间", "现在出发"),
    ("foundation-006", "喜好与问答", "你喜欢食物吗"),
    ("foundation-007", "人物称呼", "他们是谁"),
    ("foundation-008", "看见与指向", "看见他，也看见她"),
    ("foundation-008b", "复数形式", "书、门与盒子"),
    ("foundation-009", "冠词、拥有与指示", "这些书与那些书"),
    ("foundation-010", "空间与方位", "书在哪里"),
    ("foundation-011", "房间与门", "门里与门外"),
    ("foundation-012", "一天中的时间", "从早晨到夜晚"),
    ("foundation-013", "表达与工具词", "我知道，也会使用"),
    ("foundation-014", "比较与过去时间", "一天前的这里与那里"),
];

pub(crate) fn apply_foundation_display_titles(course: &mut CoursePack) {
    for lesson in course
        .stages
        .iter_mut()
        .flat_map(|stage| stage.lessons.iter_mut())
    {
        if let Some((_, title, reading_title)) = FOUNDATION_DISPLAY_TITLES
            .iter()
            .find(|(id, _, _)| *id == lesson.id)
        {
            lesson.title = (*title).to_owned();
            lesson.reading.title = (*reading_title).to_owned();
        }
    }
}

pub fn load() -> anyhow::Result<CoursePack> {
    let mut course = CoursePack::embedded()?;
    let stage = course
        .stages
        .first_mut()
        .context("foundation course has no stage")?;
    for source in EXTRA_LESSONS {
        let lesson: Lesson = serde_json::from_str(source)
            .context("failed to parse an embedded foundation lesson")?;
        stage.lessons.push(lesson);
    }
    apply_foundation_display_titles(&mut course);
    course.version = 7;
    Ok(course)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validator::validate_course;

    #[test]
    fn expanded_course_contains_only_opened_words() {
        let course = load().expect("course should load");
        assert_eq!(course.stages[0].lessons.len(), 15);
        assert_eq!(validate_course(&course), Ok(()));
    }

    #[test]
    fn foundation_lessons_have_descriptive_display_titles() {
        let course = load().expect("course should load");
        let lessons = &course.stages[0].lessons;
        assert_eq!(lessons.len(), FOUNDATION_DISPLAY_TITLES.len());
        for (lesson, (id, title, reading_title)) in lessons.iter().zip(FOUNDATION_DISPLAY_TITLES) {
            assert_eq!(&lesson.id, id);
            assert_eq!(&lesson.title, title);
            assert_eq!(&lesson.reading.title, reading_title);
        }
    }
}
