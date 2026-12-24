#include "IPDEarlyReply.h"
#include <errno.h>
#include <stdint.h>
#include <sys/socket.h>

IPDEarlyReply ipd_early_reply(int fd, void *buf, size_t n) {
    uint8_t one;
    ssize_t r;
    do r = recv(fd, buf ? buf : &one, buf ? n : 1, MSG_PEEK | MSG_DONTWAIT); while (r < 0 && errno == EINTR);
    if (r < 0) return errno == EAGAIN || errno == EWOULDBLOCK ? IPDReplyNone : IPDReplyGone;
    if (r == 0) return IPDReplyGone;
    if (!buf || (size_t)r < n) return IPDReplyNone;
    do r = recv(fd, buf, n, MSG_DONTWAIT); while (r < 0 && errno == EINTR); // all of it is there
    return r == (ssize_t)n ? IPDReplyHere : IPDReplyGone;
}
