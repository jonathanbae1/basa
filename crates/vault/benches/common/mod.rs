pub fn pages(count: usize) -> Vec<(String, Vec<u8>)> {
    (0..count).map(|i| (
        format!("page-{i:05}.md"),
        format!("---\nid: page-{i:05}\n---\n# Project note {i}\n\nMeeting notes and weekly project plan. 한국어 업무 계획\n").into_bytes(),
    )).collect()
}
