# Can a revoked invitation work again?

You revoke a team invitation and send a replacement to the same account.
The recipient clicks the link in the **first** email. Your service checks
that the account has a pending invitation. Would you let the recipient in?

Compare the two links in one execution. Then choose a repair that still
lets a legitimate recipient join. You only need a browser.

## Check what the service promises

Predict which rule will stop a revoked link and still let a replacement
work. Run all eight checks here to compare the rules.

```{raw} html
<section id="invitation-lab" aria-label="Invitation checks" hidden>
  <div class="fence-controls">
    <button id="invitation-run" type="button">Compare invitation rules</button>
    <button id="invitation-stop" type="button" hidden>Cancel</button>
  </div>
  <p role="status"></p>
  <div id="invitation-detail" tabindex="-1" hidden></div>
</section>
```

To step through the same model, open the
{workbench}`browser workbench <invitation-reissue>`.
You can also download the {download}`invitation model <invitation_reissue.model>`
for offline use.

1. Select `AccountMatch` and `SomeInvitationWasPending`. Choose **Run check**.
   The claim asks whether *some* invitation was pending immediately
   before each acceptance. Does it tell you which link the recipient used?
2. Keep `AccountMatch`. Run `OnlyPresentedPending`. This claim asks whether
   the invitation **being accepted** was pending immediately beforehand.
3. Set **State** to `3`, then `4`. Expand **Full state** at each step.
   Which token was pending? Which token changed to `Accepted`?
   Replay the execution and explain how both results can be correct.

```{raw} html
<details><summary>Compare the two tokens</summary>
<p>The service issues the old token, revokes it, then issues a replacement.
At state 3 the old token is Revoked and the new one is Pending.
The call <code>presentOld()</code> changes the old token to Accepted.
The replacement satisfies the account check even though the recipient
used the revoked link.</p>
</details>
```

Read this part of the second claim in the model.

```text
(oldToken != Accepted and oldToken' == Accepted) implies oldToken == Pending
```

The prime in `oldToken'` selects the value after the action. The expression
asks what was true just before the old token became accepted. The full
[action invariant](model-language.md) checks both tokens.

## Try to break the weaker claim

Select `NoPendingCheck` and run `SomeInvitationWasPending`. Can you
explain the failure without a replacement email? Compare states
`2` and `3`, then replay the shorter execution. What defect can the weaker claim still catch?

```{raw} html
<details><summary>Explain the shorter failure</summary>
<p>At state 2 the first invitation is Revoked and the replacement is
Unissued. The service accepts the old token in one more step. Neither
invitation was pending before that step. The weaker claim catches this
case because no replacement can hide the mistake.</p>
</details>
```

## Choose a repair

A teammate proposes blocking the whole account after revocation.
Another proposes checking the exact token. For each of `AccountBlock`
and `Exact`, run both checks below before opening the answer.

| Question | Check |
| --- | --- |
| Was each accepted token pending immediately before acceptance? | `OnlyPresentedPending` |
| Can the replacement work while the original stays revoked? | `FreshApprovalAfterRevocation` |

```{raw} html
<details><summary>Decide which repair to ship</summary>
<p>Both repairs satisfy the action invariant. AccountBlock also prevents
the replacement from being accepted, so the second check is unreachable.
Exact allows the fourth call to be <code>presentNew()</code>. Replay
that witness. It preserves the old revocation and accepts the new token.
This is evidence that the replacement can work. It gives no guarantee
that a recipient will use it.</p>
</details>
```

A cutoff leaves the question open. This model covers one account,
two tokens and one reissue. It omits expiration times and message delivery.

Next, [investigate a delayed write](fencing.md). Can a value you see
after a lease changes tell you when the write took effect?
