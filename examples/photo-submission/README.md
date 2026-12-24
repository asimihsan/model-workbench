# Which cursor belongs in a photo import?

An evening photo uploads first. A morning photo uploads later. The reader imports the photos it can see and saves a cursor for its next scan.

With the capture-time cursor, look for three steps. Submit the evening photo, import it, then submit the morning photo. The morning photo has been submitted, but its timestamp is behind the reader's cursor. A successful batch is also reachable if both uploads finish before the first scan. That success does not establish safety for other schedules.

The append-position cursor records where each photo entered the album. The morning photo enters at position two, so a second scan can import it even though its capture time is earlier. Run SplitImportComplete to require a scan before the morning upload. Only the append-position policy can then complete the album.

The model fixes the upload order and allows the reader to scan at any point. It completes an import and saves its cursor in one step. It leaves crash recovery, timestamp ties, duplicate uploads, and eventual scheduling out of scope.
