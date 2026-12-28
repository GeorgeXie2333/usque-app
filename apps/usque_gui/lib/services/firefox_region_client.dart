/// An ephemeral WARP handshake. Credentials and their renewal never cross
/// this interface. Only a client with a registered provider can implement it.
/// No desktop or Android production client advertises it yet.
abstract interface class FirefoxRegionClient {
  /// Create an inert local operation. The first network action is [review].
  FirefoxRegionAttempt firefoxRegionAttempt(String profileId);
}

abstract interface class FirefoxRegionAttempt {
  Future<FirefoxReview> review({required int acceptedVersion});
  Future<void> connect(FirefoxNode selected, {required int acceptedVersion});

  /// Invalidate pending callbacks before returning, even during sign-in.
  void cancel();
}

// Version 2 requires explicit acknowledgement of the lack of Mozilla approval.
const firefoxNoticeVersion = 2;

/// Fixed categories only. Provider responses must never become dialog text.
enum FirefoxRegionFailure implements Exception {
  account,
  quota,
  rateLimited,
  changed,
  timeout,
  proxy,
  warp,
}

typedef FirefoxNode = ({
  String operation,
  String id,
  String country,
  String peer,
});

/// A local, bounded view. The engine rechecks the binding before issuing a pass.
typedef FirefoxReview = ({
  String maskedAccount,
  int? remainingBytes,
  Duration validFor,
  List<FirefoxNode> nodes,
});
