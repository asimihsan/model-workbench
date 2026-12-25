# Does "nothing new" mean that nothing is new?

A harbor keeps three copies of its logbook. The head keeper writes each new page into two of them at once, and the third copy follows later. A pilot comes back from sea with a bookmark and asks which pages come after it. Every page that is written after the pilot is back also comes by messenger. When an answer says "nothing new", the pilot stops asking and moves the bookmark to whatever page a messenger brings.

That answer may come from a copy that is behind. It then hides a page that the pilot hasn't read, and the next messenger carries the bookmark past it.

```sh
model-workbench check copied_logbook.model --all --trace-dir witnesses
```

| Rule | What to look for |
|---|---|
| AnyCopy | The pilot asks a copy that is still empty and hears "nothing new". A messenger brings page two, and the bookmark passes page one. |
| HeadToldAtOnce | The pilot asks the head keeper. If another keeper takes over, the old one knows at once and stops answering. A new head keeper always has every page, so no page is skipped. |
| HeadNotTold | The keeper at the tower takes over, and the keeper at the pier hasn't heard. The pier still answers as head, from a copy that no longer gets the new pages. |
| TwoOfThree | The pilot asks two copies. Every page is in at least two of the three, so one of the answers knows about it. No page is skipped, even while a replaced keeper still answers. |
| TwoOfThreeLostPage | Both answers were right. Then the messenger with page one gets lost, and page two moves the bookmark past it. |
| TwoOfThreeOvertaken | No messenger gets lost, but the one with page two arrives first. The bookmark passes page one. |
| AllFaults | Any copy may answer, a replaced keeper may still act as head, and messengers may get lost or overtake each other. The pilot can skip a page. |
| PreviousPageKnown | The bookmark moves only to the page that directly follows it. If a messenger brings any other new page, the pilot asks again. This is the only change from **AllFaults**, and no page is skipped. |

The last rule still has a limit. `BehindAndUnaware` is reachable, so the pilot can miss the newest page and not know it until a later page arrives. A real reader would also ask again from time to time.

**Try another question.** Add `find reachable BehindAndUnaware in TwoOfThree expect unreachable`. Two copies tell the pilot what is new now, as long as no messenger gets lost. The previous page tells the pilot what is missing. Neither rule does the other's work.

## Where you meet this in software

Many clients catch up from a replica first and then follow live updates. If that replica is behind, or is a former leader that doesn't know about its successor, an empty answer proves nothing. The first live update then moves the saved position past whatever the replica didn't have.

The [Raft paper](https://raft.github.io/raft.pdf) handles both halves. In section 8, a leader checks with a majority that it hasn't been deposed before it answers a read-only request. In section 5.3, a follower refuses new log entries unless it already has the entry that comes directly before them. The etcd documentation describes the same choice for its clients: [a read that goes through consensus, or a cheaper one that may return stale data](https://etcd.io/docs/v3.6/learning/api_guarantees/).

## What the model leaves out

There are two pages, three copies and one pilot, who returns once. The two answers arrive in one step, and so do the two copies of a new page. No copy loses or changes a page. Messengers arrive in the order in which the pages were written, except in **TwoOfThreeOvertaken**, **AllFaults**, and **PreviousPageKnown**. The model doesn't check that the pilot reads every page in the end. A result of `holds` covers only this small case.

Messengers start collecting newly written pages when the pilot returns.
The pilot opens those messages after the final answer. Starting to
collect earlier covers pages written while the pilot is still asking.
