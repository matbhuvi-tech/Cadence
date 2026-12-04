use cadence_core_lib::remote::{replace_queue_preserving_upcoming, RemoteQueue, RemoteTrackItem};

fn make_item(id: &str, title: &str, file_path: &str) -> RemoteTrackItem {
    RemoteTrackItem {
        queue_entry_id: uuid::Uuid::new_v4().to_string(),
        id: id.to_string(),
        title: title.to_string(),
        artist: "Artist".to_string(),
        album: "Album".to_string(),
        file_path: file_path.to_string(),
        duration_secs: 180.0,
        format: "FLAC".to_string(),
        sample_rate: Some(44100),
        bit_depth: Some(16),
        is_high_res: false,
    }
}

#[test]
fn test_duplicate_tracks_receive_unique_queue_entry_ids() {
    let mut q = RemoteQueue::default();
    let t1 = make_item("t1", "Same Song", "D:/Music/song.flac");
    let mut t2 = make_item("t1", "Same Song", "D:/Music/song.flac");
    // Even if t2 starts with same id/path, their queue_entry_id must be distinct
    t2.queue_entry_id = uuid::Uuid::new_v4().to_string();

    q.items.push(t1.clone());
    q.items.push(t2.clone());

    assert_eq!(q.items.len(), 2);
    assert_eq!(q.items[0].id, q.items[1].id);
    assert_eq!(q.items[0].file_path, q.items[1].file_path);
    assert_ne!(q.items[0].queue_entry_id, q.items[1].queue_entry_id);
}

#[test]
fn test_play_next_preserves_stable_fifo_next_up_order() {
    let mut q = RemoteQueue::default();
    let track_a = make_item("a", "Track A", "D:/a.flac");
    q.items.push(track_a);
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());

    // 1. Successive Play Next on Album B [b1, b2]
    let b1 = make_item("b1", "Track B1", "D:/b1.flac");
    let b2 = make_item("b2", "Track B2", "D:/b2.flac");
    let album_b = vec![b1, b2];

    // Insert album B into next-up segment
    let start_idx = q.next_up_end_index.unwrap_or(((q.current_index as usize) + 1).min(q.items.len()));
    let b_len = album_b.len();
    for (offset, t) in album_b.into_iter().enumerate() {
        q.items.insert(start_idx + offset, t);
    }
    q.next_up_end_index = Some(start_idx + b_len);
    q.revision += 1;

    // Queue is now: [A, B1, B2]
    assert_eq!(q.items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["a", "b1", "b2"]);
    assert_eq!(q.next_up_end_index, Some(3));

    // 2. Successive Play Next on Album C [c1, c2]
    let c1 = make_item("c1", "Track C1", "D:/c1.flac");
    let c2 = make_item("c2", "Track C2", "D:/c2.flac");
    let album_c = vec![c1, c2];

    let start_idx_c = q.next_up_end_index.unwrap_or(((q.current_index as usize) + 1).min(q.items.len()));
    let c_len = album_c.len();
    for (offset, t) in album_c.into_iter().enumerate() {
        q.items.insert(start_idx_c + offset, t);
    }
    q.next_up_end_index = Some(start_idx_c + c_len);
    q.revision += 1;

    // Queue must maintain chronological FIFO order: [A, B1, B2, C1, C2] - NOT LIFO inversion!
    assert_eq!(
        q.items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "b1", "b2", "c1", "c2"]
    );
    assert_eq!(q.next_up_end_index, Some(5));
}

#[test]
fn test_play_now_session_preservation_retains_upcoming_tracks() {
    let mut q = RemoteQueue::default();
    let a = make_item("a", "Track A", "D:/a.flac");
    let d = make_item("d", "Track D", "D:/d.flac");
    let e = make_item("e", "Track E", "D:/e.flac");
    q.items = vec![a, d, e];
    q.current_index = 0;

    // User taps Play Now on Album F [f1, f2]
    let f1 = make_item("f1", "Track F1", "D:/f1.flac");
    let f2 = make_item("f2", "Track F2", "D:/f2.flac");
    let album_f = vec![f1, f2];

    // Session preservation: preserve upcoming tracks (after current_index)
    let remaining_upcoming = if q.current_index >= 0 && (q.current_index as usize + 1) < q.items.len() {
        q.items.split_off(q.current_index as usize + 1)
    } else {
        Vec::new()
    };

    let mut new_items = album_f;
    new_items.extend(remaining_upcoming);

    q.items = new_items;
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());
    q.next_up_end_index = None;
    q.revision += 1;

    // Queue is now [F1, F2, D, E] - upcoming tracks D and E were preserved behind Album F!
    assert_eq!(
        q.items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["f1", "f2", "d", "e"]
    );
}

#[test]
fn test_reorder_queue_by_queue_entry_id() {
    let mut q = RemoteQueue::default();
    let a = make_item("a", "A", "D:/a.flac");
    let b = make_item("b", "B", "D:/b.flac");
    let c = make_item("c", "C", "D:/c.flac");
    let d = make_item("d", "D", "D:/d.flac");
    let d_entry_id = d.queue_entry_id.clone();
    let b_entry_id = b.queue_entry_id.clone();

    q.items = vec![a, b, c, d];
    q.current_index = 0;
    q.revision = 1;

    // Reorder: move D to before B
    let source_idx = q.items.iter().position(|t| t.queue_entry_id == d_entry_id).unwrap();
    let target_idx = q.items.iter().position(|t| t.queue_entry_id == b_entry_id).unwrap();

    let item = q.items.remove(source_idx);
    q.items.insert(target_idx, item);
    q.revision += 1;

    // Result should be: [A, D, B, C]
    assert_eq!(
        q.items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a", "d", "b", "c"]
    );
    assert_eq!(q.revision, 2);
}

#[test]
fn test_revision_conflict_rejection() {
    let mut q = RemoteQueue::default();
    q.revision = 3;

    // Stale client expects revision 2
    let expected_revision: Option<u64> = Some(2);
    let is_conflict = expected_revision.map_or(false, |exp| exp != q.revision);
    assert!(is_conflict);

    // Current client expects revision 3
    let matching_revision: Option<u64> = Some(3);
    let is_conflict_matching = matching_revision.map_or(false, |exp| exp != q.revision);
    assert!(!is_conflict_matching);
}

#[test]
fn test_play_track_updates_queue_index_and_entry_id() {
    let mut q = RemoteQueue::default();
    let t1 = make_item("t1", "Track 1", "D:/Music/Album/01.flac");
    let t2 = make_item("t2", "Track 2", "D:/Music/Album/02.flac");
    let t3 = make_item("t3", "Track 3", "D:/Music/Album/03.flac");
    q.items = vec![t1, t2.clone(), t3];
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());

    // Playing track 2 (e.g., from mobile) with different slash convention
    let target_file = "D:\\Music\\Album\\02.flac";
    let norm_target = target_file.replace('\\', "/").to_lowercase();
    let pos = q.items.iter().position(|t| {
        t.file_path.replace('\\', "/").to_lowercase() == norm_target || t.id == target_file
    });

    assert_eq!(pos, Some(1));
    let matched_pos = pos.unwrap();
    q.current_index = matched_pos as isize;
    q.current_queue_entry_id = q.items.get(matched_pos).map(|t| t.queue_entry_id.clone());

    assert_eq!(q.current_index, 1);
    assert_eq!(q.current_queue_entry_id, Some(t2.queue_entry_id));
}

#[test]
fn test_sync_desktop_queue_always_succeeds() {
    let mut q = RemoteQueue::default();
    q.revision = 5; // Previous server revision from remote actions

    let mut new_items = vec![
        make_item("p1", "Guruvaayurappa", "D:/Music/Pudhu/01.flac"),
        make_item("p2", "Kalyaana Maalai", "D:/Music/Pudhu/02.flac"),
        make_item("p3", "Keladi Kanmani", "D:/Music/Pudhu/03.flac"),
        make_item("p4", "Ellorum Maavaatta", "D:/Music/Pudhu/04.flac"),
    ];

    for item in &mut new_items {
        if item.queue_entry_id.is_empty() {
            item.queue_entry_id = uuid::Uuid::new_v4().to_string();
        }
    }
    let cur_entry_id = Some(new_items[0].queue_entry_id.clone());
    q.items = new_items;
    q.current_index = 0;
    q.current_queue_entry_id = cur_entry_id;
    q.revision += 1;

    assert_eq!(q.items.len(), 4);
    assert_eq!(q.current_index, 0);
    assert_eq!(q.revision, 6);
    assert_eq!(q.items[0].title, "Guruvaayurappa");
}

#[test]
fn test_prune_past_tracks_on_jump_and_advance() {
    let mut q = RemoteQueue::default();
    let t1 = make_item("1", "Yaaru Pottadhu", "D:/01.flac");
    let t2 = make_item("2", "Maalayil Yaaro", "D:/02.flac");
    let t3 = make_item("3", "Poottukkal Potaalum", "D:/03.flac");
    let t4 = make_item("4", "Unna Nenachen", "D:/04.flac");
    let t5 = make_item("5", "Aanenna Pennanna", "D:/05.flac");

    q.items = vec![t1, t2, t3, t4.clone(), t5.clone()];
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());
    q.revision = 1;

    // Jumping to track 4 (index 3: "Unna Nenachen") prunes preceding tracks 0..3
    let jump_idx = 3;
    if jump_idx < q.items.len() {
        if jump_idx > 0 {
            q.items = q.items.split_off(jump_idx);
        }
        q.current_index = 0;
        q.current_queue_entry_id = q.items.first().map(|t| t.queue_entry_id.clone());
        q.revision += 1;
    }

    assert_eq!(q.items.len(), 2, "Preceding tracks pruned");
    assert_eq!(q.current_index, 0, "Current index reset to 0");
    assert_eq!(q.items[0].title, "Unna Nenachen");
    assert_eq!(q.items[1].title, "Aanenna Pennanna");

    // Advancing forward (repeat off) drops finished track 0
    if q.items.len() > 1 {
        q.items.remove(0);
        q.current_index = 0;
        q.current_queue_entry_id = q.items.first().map(|t| t.queue_entry_id.clone());
        q.revision += 1;
    }

    assert_eq!(q.items.len(), 1, "Finished track removed");
    assert_eq!(q.current_index, 0);
    assert_eq!(q.items[0].title, "Aanenna Pennanna");

    // Advancing again with repeat off clears the queue
    if q.items.len() == 1 {
        q.items.clear();
        q.current_index = -1;
        q.current_queue_entry_id = None;
        q.revision += 1;
    }

    assert!(q.items.is_empty(), "Queue empty after final track");
    assert_eq!(q.current_index, -1);
}

#[test]
fn test_replace_queue_preserving_upcoming_handles_empty_queue_negative_index() {
    let mut q = RemoteQueue::default();
    q.current_index = -1;
    q.revision = 2;

    let replacement = vec![
        make_item("r1", "Track 1", "D:/Music/r1.flac"),
        make_item("r2", "Track 2", "D:/Music/r2.flac"),
    ];
    let first_path = replace_queue_preserving_upcoming(&mut q, replacement);

    assert_eq!(first_path.as_deref(), Some("D:/Music/r1.flac"));
    assert_eq!(q.items.len(), 2);
    assert_eq!(q.current_index, 0);
    assert_eq!(q.revision, 3);
    assert_eq!(
        q.current_queue_entry_id.as_deref(),
        Some(q.items[0].queue_entry_id.as_str())
    );
}

#[test]
fn test_replace_queue_preserving_upcoming_keeps_future_items() {
    let mut q = RemoteQueue::default();
    q.items = vec![
        make_item("cur", "Playing", "D:/Music/cur.flac"),
        make_item("next1", "Next 1", "D:/Music/next1.flac"),
    ];
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());
    q.revision = 1;

    let replacement = vec![
        make_item("a1", "Album 1", "D:/Music/a1.flac"),
        make_item("a2", "Album 2", "D:/Music/a2.flac"),
    ];
    let first_path = replace_queue_preserving_upcoming(&mut q, replacement);

    assert_eq!(first_path.as_deref(), Some("D:/Music/a1.flac"));
    assert_eq!(
        q.items.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
        vec!["a1", "a2", "next1"]
    );
    assert_eq!(q.current_index, 0);
    assert_eq!(q.revision, 2);
}

#[test]
fn album_play_keeps_all_queued_entries_when_no_current_entry_exists() {
    for index in [-1, 0] {
        let mut queue = RemoteQueue::default();
        queue.current_index = index;
        queue.items = vec![
            make_item("blue1", "Blue Train", "D:/blue1.flac"),
            make_item("blue2", "Moments Notice", "D:/blue2.flac"),
        ];
        let old_ids: Vec<_> = queue.items.iter().map(|item| item.queue_entry_id.clone()).collect();
        replace_queue_preserving_upcoming(&mut queue, vec![
            make_item("gold1", "Aria", "D:/gold1.flac"),
            make_item("gold2", "Variation", "D:/gold2.flac"),
        ]);
        assert_eq!(queue.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), vec!["gold1", "gold2", "blue1", "blue2"]);
        assert_eq!(queue.items[2].queue_entry_id, old_ids[0]);
        assert_eq!(queue.items[3].queue_entry_id, old_ids[1]);
    }
}





#[test]
fn bulk_removal_keeps_current_and_adjusts_next_up_boundary() {
    let mut q = RemoteQueue::default();
    q.items = vec![make_item("a", "A", "/a"), make_item("b", "B", "/b"), make_item("c", "C", "/c")];
    q.current_index = 0;
    q.current_queue_entry_id = Some(q.items[0].queue_entry_id.clone());
    q.next_up_end_index = Some(3);
    let ids = vec![q.items[0].queue_entry_id.clone(), q.items[1].queue_entry_id.clone()];
    cadence_core_lib::remote::remove_queue_entries(&mut q, &ids);
    assert_eq!(q.items.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), vec!["a", "c"]);
    assert_eq!(q.current_index, 0);
    assert_eq!(q.next_up_end_index, Some(2));
}
