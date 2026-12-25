import Foundation

/// Meeting a home by the code it shows. The core does the talking; this carries its requests to the
/// meeting server and asks the person one question.
enum Meeting {
    /// The first step of the join that follows a yes on both sides.
    static func run(_ link: PairLink, on session: URLSession,
                    isMine: (String) async throws -> Bool) async throws -> JoinStep {
        let facts = DeviceFacts.current()
        var step = try await NodeCore.beginMeeting(link, name: facts.name, os: facts.os)
        guard let handle = step.handle, let app = step.app else {
            throw BoxError.server("That code could not be read.")
        }
        do {
            while true {
                try Task.checkCancellation()
                if let send = step.send {
                    let request = try Joining.request(app: app, path: send.path, body: send.body)
                    step = try await NodeCore.nextMeeting(handle, heard: hear(request, on: session))
                } else if let home = step.met {
                    step = try await NodeCore.answerMeeting(handle, mine: isMine(home.name))
                } else if let joining = step.joining {
                    return joining
                } else {
                    throw BoxError.server("It did not work: \(step.ended ?? "no reason given"). Show a new code and scan it.")
                }
            }
        } catch {
            // Tell the home, so that it need not wait. The answer does not matter.
            if let last = await NodeCore.cancelMeeting(handle),
               let request = try? Joining.request(app: app, path: last.path, body: last.body) {
                Task.detached { _ = try? await URLSession.shared.data(for: request) }
            }
            throw error
        }
    }

    private static func hear(_ request: URLRequest, on session: URLSession) async throws -> Joining.Heard {
        do {
            let (data, response) = try await session.data(for: request)
            return Joining.hear(response, for: request, data: data)
        } catch let error as URLError {
            if error.code == .cancelled { throw CancellationError() }
            return Joining.Heard()
        }
    }
}
