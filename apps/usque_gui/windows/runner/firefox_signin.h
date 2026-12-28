#ifndef USQUE_WINDOWS_FIREFOX_SIGNIN_H_
#define USQUE_WINDOWS_FIREFOX_SIGNIN_H_

#include <flutter/encodable_value.h>
#include <flutter/method_channel.h>
#include <flutter/method_result.h>
#include <windows.h>

#include <memory>
#include <string>

class FirefoxSignIn {
 public:
  FirefoxSignIn(HWND parent,
                flutter::MethodChannel<flutter::EncodableValue>* channel);
  ~FirefoxSignIn();

  void Open(
      const std::string& url,
      const std::string& user_agent,
      std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result);
  void Close();

 private:
  struct Session;
  HWND parent_;
  flutter::MethodChannel<flutter::EncodableValue>* channel_;
  std::shared_ptr<Session> current_;
};

#endif
