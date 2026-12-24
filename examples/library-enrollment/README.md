# Where does a new member start reading?

A club bulletin already holds one announcement when a member enrolls. The member owes only later announcements and can open the bulletin after enrolling.

Assume the member arrives with page two saved for another bulletin. That earlier reading session is outside this model. **ForeignBookmark** copies that page number to the club bulletin. This moves the bookmark beyond the club bulletin at enrollment. When the club publishes its next announcement, the bookmark already treats that page as read.

**SnapshotOnOpen** uses the club's own page numbers. It still skips an announcement posted after enrollment and before the member opens the bulletin because opening advances the bookmark to the latest page. It can still succeed when the member opens the bulletin before the announcement arrives.

**MemberBookmark** records the club's page at enrollment and preserves it when the bulletin opens. Find the witness where the club posts an announcement while the member is waiting and the member reads it after opening the bulletin.

The model has one member, one club bulletin, and two announcements. A page published before enrollment lies outside the member's obligation. Reading and saving the bookmark are atomic. The model checks that an owed page stays readable, with no assumption about how soon the member opens the bulletin.
