# The owner's accounts elsewhere, added when they were wanted. A first site has
# none of them.
{
  fleet = {
    operator = {
      # What the identity provider says the owner's e-mail is.
      email = "alice@example.org";
      # Who the machine's commits are by.
      gitName = "Alice Example";
      gitEmail = "alice@example.org";
    };
    # The GitHub account the apps' repositories are in, and its number: the
    # one copy of "whose code this machine runs" that Daedalus cannot write.
    github.owner = "alice";
    github.expectedOwnerId = 1;
    # The mail relay. Its password: site/vault/modules/mail/smtp-app-password.sops.
    mail.smtpHost = "smtp.example.org";
  };
}
