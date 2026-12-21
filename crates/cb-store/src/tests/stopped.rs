//! The note left with an essay for next time: kept, changed, taken away, and gone with the essay.

use cb_types::DocId;

use super::store;
use crate::StoreError;

#[tokio::test]
async fn a_note_for_next_time_is_kept_changed_and_taken_away() {
    let (s, _dir) = store();
    let d = s.docs();
    let essay = d.upsert(r"C:\Essays\Lewis.md".into(), "Lewis".into(), 3).await.expect("essay");
    assert_eq!(d.where_stopped(essay.id).await.expect("none yet"), None);
    d.set_where_stopped(essay.id, Some("Next: answer Lewis's objection".into())).await.expect("left");
    assert_eq!(d.where_stopped(essay.id).await.expect("read").as_deref(), Some("Next: answer Lewis's objection"));
    d.set_where_stopped(essay.id, Some("  Next: the second premise ".into())).await.expect("changed");
    assert_eq!(d.where_stopped(essay.id).await.expect("read").as_deref(), Some("Next: the second premise"));
    // An empty line takes it away, as nothing does.
    d.set_where_stopped(essay.id, Some("   ".into())).await.expect("emptied");
    assert_eq!(d.where_stopped(essay.id).await.expect("read"), None);
    d.set_where_stopped(essay.id, None).await.expect("nothing to take away");
    let unknown = d.set_where_stopped(DocId::new(), Some("lost".into())).await;
    assert!(matches!(unknown, Err(StoreError::NotFound)), "{unknown:?}");
}
